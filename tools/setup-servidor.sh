#!/usr/bin/env bash
# Configura este PC como servidor remoto con WireGuard + UFW + SSH endurecido + tmux + linger.
# Ejecutar con: sudo bash tools/setup-servidor.sh
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "Ejecuta este script con sudo: sudo bash $0" >&2
  exit 1
fi

USUARIO="${SUDO_USER:-hagans}"
PROYECTO="$(cd "$(dirname "$0")/.." && pwd)"
DIR_SECRETOS="$PROYECTO/secretos"
DIR_WG_CLIENTES="$DIR_SECRETOS/wireguard"
PUERTO_WG=51820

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

echo "==> 6. Endureciendo y activando sshd (solo clave pública, sin root)..."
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

echo ""
echo "=== LISTO ==="
echo "Perfil otro PC: $DIR_WG_CLIENTES/pc-remoto.conf"
echo "Perfil móvil:   $DIR_WG_CLIENTES/movil.conf"
echo ""
echo "QR para la app oficial de WireGuard en el móvil:"
if command -v qrencode >/dev/null; then
  qrencode -t ansiutf8 < "$DIR_WG_CLIENTES/movil.conf"
else
  echo "(Instala qrencode para ver el QR en terminal)"
fi
