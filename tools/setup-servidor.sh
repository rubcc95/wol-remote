#!/usr/bin/env bash
# Configura este PC como servidor remoto completo e idempotente:
#   - WireGuard (wg0) + perfiles de cliente (pc-remoto.conf / movil.conf)
#   - UFW (puerto 51820/udp y tráfico en wg0)
#   - SSH endurecido (solo clave pública, sin root) + ssh-keygen -A
#   - tmux + linger (opencode-server solo en modo servidor)
#   - wol-pc-sync.service / wol-pc-sync.timer (latido y sync solo en modo servidor)
#   - Limine: Servidor (multi-user.target) por defecto + entrada /Escritorio
#
# Uso:
#   sudo bash tools/setup-servidor.sh              # configuración completa
#   sudo bash tools/setup-servidor.sh --solo-limine # refrescar Limine tras actualizar kernel
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "Ejecuta este script con sudo: sudo bash $0" >&2
  exit 1
fi

SOLO_LIMINE=false
if [[ "${1:-}" == "--solo-limine" ]]; then
  SOLO_LIMINE=true
elif [[ -n "${1:-}" ]]; then
  echo "Opción desconocida: $1" >&2
  echo "Uso: sudo bash $0 [--solo-limine]" >&2
  exit 1
fi

USUARIO="${SUDO_USER:-hagans}"
PROYECTO="$(cd "$(dirname "$0")/.." && pwd)"
DIR_SECRETOS="$PROYECTO/secretos"
DIR_WG_CLIENTES="$DIR_SECRETOS/wireguard"
PUERTO_WG=51820

configurar_limine() {
  local limine_default="/etc/default/limine"
  local limine_conf="/boot/limine.conf"
  local backup_suffix=".bak.$(date +%Y%m%d-%H%M%S)"

  if [[ ! -f "$limine_default" || ! -f "$limine_conf" ]]; then
    echo "No se encontró $limine_default o $limine_conf." >&2
    exit 1
  fi

  cp -a "$limine_default" "${limine_default}${backup_suffix}"
  cp -a "$limine_conf" "${limine_conf}${backup_suffix}"
  echo "==> Limine: copias de seguridad creadas con sufijo ${backup_suffix}"

  if ! grep -q 'systemd\.unit=multi-user\.target' "$limine_default"; then
    printf '\nKERNEL_CMDLINE[default]+=" systemd.unit=multi-user.target"\n' >> "$limine_default"
    echo "==> Limine: añadido systemd.unit=multi-user.target en $limine_default"
  else
    echo "==> Limine: $limine_default ya incluye systemd.unit=multi-user.target"
  fi

  if command -v limine-update >/dev/null 2>&1; then
    echo "==> Limine: ejecutando limine-update..."
    limine-update
  else
    echo "Aviso: limine-update no encontrado; omitiendo regeneración." >&2
  fi

  python3 - "$limine_conf" <<'PY'
import re
import sys

path = sys.argv[1]
with open(path, "r", encoding="utf-8") as f:
    text = f.read()

replacements = {
    "timeout": "5",
    "quiet": "no",
    "default_entry": "2",
    "remember_last_entry": "no",
}
for key, val in replacements.items():
    pattern = re.compile(rf"^{key}:.*$", re.MULTILINE)
    if pattern.search(text):
        text = pattern.sub(f"{key}: {val}", text, count=1)
    else:
        text = f"{key}: {val}\n" + text

m = re.search(
    r"(?ms)^[ \t]*//linux-cachyos\s*\n(.*?)(?=^[ \t]*//|^[ \t]*/\+|^[ \t]*/[^/]|\Z)",
    text,
)
if not m:
    raise SystemExit("No se encontró la entrada //linux-cachyos en /boot/limine.conf")

block = m.group(1)
fields = {}
for name in ("protocol", "module_path", "path", "cmdline"):
    fm = re.search(rf"^[ \t]*{name}:\s*(.+?)\s*$", block, re.MULTILINE)
    if fm:
        fields[name] = fm.group(1).strip()

for req in ("protocol", "module_path", "path", "cmdline"):
    if req not in fields:
        raise SystemExit(f"Falta el campo '{req}:' en //linux-cachyos")

desk_cmd = re.sub(r"\bsystemd\.unit=\S+", "", fields["cmdline"]).strip()
desk_cmd = re.sub(r"\s{2,}", " ", desk_cmd) + " systemd.unit=graphical.target"

marker_start = "# BEGIN wol-remote Escritorio"
marker_end = "# END wol-remote Escritorio"
text = re.sub(
    rf"\n?{re.escape(marker_start)}.*?{re.escape(marker_end)}\n?",
    "\n",
    text,
    flags=re.DOTALL,
)

entry = (
    f"\n{marker_start}\n"
    "/Escritorio\n"
    "  comment: Arranque gráfico (sin OpenCode server ni latidos al Worker)\n"
    f"  protocol: {fields['protocol']}\n"
    f"  module_path: {fields['module_path']}\n"
    f"  path: {fields['path']}\n"
    f"  cmdline: {desk_cmd}\n"
    f"{marker_end}\n"
)

text = text.rstrip() + "\n" + entry
with open(path, "w", encoding="utf-8") as f:
    f.write(text)

print("==> /boot/limine.conf actualizado:")
print("    timeout: 5, quiet: no, remember_last_entry: no, default_entry: 2")
print(f"    /Escritorio -> cmdline: {desk_cmd}")
PY
}

if [[ "$SOLO_LIMINE" == true ]]; then
  configurar_limine
  exit 0
fi

if [[ ! -f "$DIR_SECRETOS/url" || ! -f "$DIR_SECRETOS/encendido" ]]; then
  echo "Faltan secretos/url o secretos/encendido. Ejecuta antes tools/desplegar.sh." >&2
  exit 1
fi

echo "==> 1. Instalando wireguard-tools y tmux..."
pacman -S --needed --noconfirm wireguard-tools tmux

echo "==> 2. Obteniendo IP pública actual desde el Worker (o fallback)..."
URL_WORKER="$(cat "$DIR_SECRETOS/url")"
CLAVE_ENC="$(cat "$DIR_SECRETOS/encendido")"
IP_PUBLICA="$(curl -fsS -H "Authorization: Bearer $CLAVE_ENC" "$URL_WORKER/ip" | sed -n 's/.*"ip"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' || true)"
if [[ -z "$IP_PUBLICA" ]]; then
  IP_PUBLICA="$(curl -4 -fsS --max-time 5 https://ifconfig.me)"
fi
echo "    Endpoint inicial: ${IP_PUBLICA}:${PUERTO_WG}"

echo "==> 3. Configurando WireGuard (/etc/wireguard/wg0.conf)..."
install -d -m 700 /etc/wireguard
install -d -m 700 -o "$USUARIO" -g "$USUARIO" "$DIR_WG_CLIENTES"

umask 077
if [[ ! -f /etc/wireguard/server.key ]]; then
  wg genkey | tee /etc/wireguard/server.key | wg pubkey > /etc/wireguard/server.pub
fi
if [[ ! -f "$DIR_WG_CLIENTES/pc-remoto.key" ]]; then
  wg genkey | tee "$DIR_WG_CLIENTES/pc-remoto.key" | wg pubkey > "$DIR_WG_CLIENTES/pc-remoto.pub"
fi
if [[ ! -f "$DIR_WG_CLIENTES/movil.key" ]]; then
  wg genkey | tee "$DIR_WG_CLIENTES/movil.key" | wg pubkey > "$DIR_WG_CLIENTES/movil.pub"
fi

SRV_PRIV="$(cat /etc/wireguard/server.key)"
SRV_PUB="$(cat /etc/wireguard/server.pub)"
PC_PRIV="$(cat "$DIR_WG_CLIENTES/pc-remoto.key")"
PC_PUB="$(cat "$DIR_WG_CLIENTES/pc-remoto.pub")"
MOV_PRIV="$(cat "$DIR_WG_CLIENTES/movil.key")"
MOV_PUB="$(cat "$DIR_WG_CLIENTES/movil.pub")"

cat > /etc/wireguard/wg0.conf <<EOF
[Interface]
Address = 10.10.0.1/24
ListenPort = ${PUERTO_WG}
PrivateKey = ${SRV_PRIV}

# Otro PC
[Peer]
PublicKey = ${PC_PUB}
AllowedIPs = 10.10.0.2/32

# Móvil
[Peer]
PublicKey = ${MOV_PUB}
AllowedIPs = 10.10.0.3/32
EOF
chmod 600 /etc/wireguard/wg0.conf

cat > "$DIR_WG_CLIENTES/pc-remoto.conf" <<EOF
[Interface]
PrivateKey = ${PC_PRIV}
Address = 10.10.0.2/32

[Peer]
PublicKey = ${SRV_PUB}
Endpoint = ${IP_PUBLICA}:${PUERTO_WG}
AllowedIPs = 10.10.0.0/24
PersistentKeepalive = 25
EOF

cat > "$DIR_WG_CLIENTES/movil.conf" <<EOF
[Interface]
PrivateKey = ${MOV_PRIV}
Address = 10.10.0.3/32

[Peer]
PublicKey = ${SRV_PUB}
Endpoint = ${IP_PUBLICA}:${PUERTO_WG}
AllowedIPs = 10.10.0.0/24
PersistentKeepalive = 25
EOF

chown -R "$USUARIO:$USUARIO" "$DIR_WG_CLIENTES"
chmod 600 "$DIR_WG_CLIENTES"/*.key "$DIR_WG_CLIENTES"/*.conf

echo "==> 4. Activando wg-quick@wg0..."
systemctl enable --now wg-quick@wg0

echo "==> 5. Configurando reglas UFW (puerto ${PUERTO_WG}/udp y tráfico en wg0)..."
ufw allow "${PUERTO_WG}/udp" comment 'WireGuard'
ufw allow in on wg0 comment 'Red privada WireGuard'
ufw status numbered

echo "==> 6. Claves de host SSH, endurecimiento y activación de sshd..."
ssh-keygen -A
install -d -m 755 /etc/ssh/sshd_config.d
cat > /etc/ssh/sshd_config.d/99-remoto.conf <<EOF
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin no
EOF
sshd -t
systemctl enable --now sshd

echo "==> 7. Activando linger para ${USUARIO} (opencode-server solo en modo servidor)..."
loginctl enable-linger "$USUARIO"

echo "==> 8. Instalando wol-pc-sync.service y wol-pc-sync.timer..."
install -m 644 "$PROYECTO/tools/wol-pc-sync.service" /etc/systemd/system/wol-pc-sync.service
install -m 644 "$PROYECTO/tools/wol-pc-sync.timer" /etc/systemd/system/wol-pc-sync.timer
systemctl daemon-reload
systemctl enable wol-pc-sync.timer

echo "==> 9. Configurando Limine (Servidor por defecto + /Escritorio)..."
configurar_limine

echo "==> 10. Enviando primer latido y sincronización..."
python3 "$PROYECTO/tools/pc-sync.py" || echo "(Aviso: no se pudo enviar el latido ahora mismo)"

echo ""
echo "=== LISTO ==="
echo "Perfil otro PC: $DIR_WG_CLIENTES/pc-remoto.conf"
echo "Perfil móvil:   $DIR_WG_CLIENTES/movil.conf"
echo "Para refrescar /Escritorio tras una actualización de kernel:"
echo "  sudo bash $0 --solo-limine"
echo ""
echo "QR para la app oficial de WireGuard en el móvil:"
if command -v qrencode >/dev/null; then
  qrencode -t ansiutf8 < "$DIR_WG_CLIENTES/movil.conf"
else
  echo "(Instala qrencode para ver el QR en terminal)"
fi
