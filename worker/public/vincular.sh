#!/usr/bin/env bash
# Vincula un PC Linux nuevo con tu servidor wol-remote (WireGuard + SSH)
# usando un código de un solo uso generado desde la web de administración.
# Uso:
#   curl -fsSL https://wol.rubcc95.workers.dev/vincular.sh | bash -s -- <CODIGO> [nombre]
set -euo pipefail

CODIGO="${1:-}"
NOMBRE="${2:-$(hostname -s 2>/dev/null || echo cliente)}"
WORKER_URL="${WOL_URL:-https://wol.rubcc95.workers.dev}"

if [[ -z "$CODIGO" ]]; then
  echo "Uso: $0 <CODIGO_UN_SOLO_USO> [nombre]" >&2
  exit 1
fi

command -v curl >/dev/null || { echo "Falta curl." >&2; exit 1; }
command -v python3 >/dev/null || { echo "Falta python3." >&2; exit 1; }
command -v wg >/dev/null || { echo "Falta wireguard-tools (instálalo con tu gestor de paquetes)." >&2; exit 1; }
command -v ssh-keygen >/dev/null || { echo "Falta openssh-client (ssh-keygen)." >&2; exit 1; }

umask 077
CFG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/wol-remote"
mkdir -p "$CFG_DIR" "$HOME/.ssh"
chmod 700 "$CFG_DIR" "$HOME/.ssh"

WG_KEY="$CFG_DIR/wg.key"
WG_PUB="$CFG_DIR/wg.pub"
if [[ ! -f "$WG_KEY" ]]; then
  wg genkey | tee "$WG_KEY" | wg pubkey > "$WG_PUB"
fi
PUB_WG="$(cat "$WG_PUB")"

SSH_KEY="$HOME/.ssh/id_ed25519"
if [[ ! -f "$SSH_KEY" ]]; then
  ssh-keygen -t ed25519 -N "" -C "wol-remote-$NOMBRE" -f "$SSH_KEY" >/dev/null
fi
PUB_SSH="$(cat "${SSH_KEY}.pub")"

PAYLOAD="$(python3 -c '
import json, sys
print(json.dumps({
    "codigo": sys.argv[1],
    "wg_pub": sys.argv[2],
    "ssh_pub": sys.argv[3],
    "nombre": sys.argv[4],
}))
' "$CODIGO" "$PUB_WG" "$PUB_SSH" "$NOMBRE")"

RESP="$(curl -fsS -X POST -H "Content-Type: application/json" -d "$PAYLOAD" "$WORKER_URL/vincular/canjear")" || {
  echo "No se pudo canjear el código (puede que ya esté usado o no sea válido)." >&2
  exit 1
}

read -r IP_WG SRV_PUB EP_IP EP_PORT USUARIO < <(python3 -c '
import json, sys
d = json.load(sys.stdin)
print(
    d.get("ip_wg") or "",
    d.get("server_wg_pub") or "",
    d.get("endpoint_ip") or "",
    d.get("endpoint_port") or 51820,
    d.get("usuario") or "hagans",
)
' <<<"$RESP")

if [[ -z "$IP_WG" || -z "$SRV_PUB" || -z "$EP_IP" ]]; then
  echo "Respuesta incompleta del servidor. ¿Ha enviado ya latido el PC servidor?" >&2
  echo "$RESP" >&2
  exit 1
fi

PRIV_WG="$(cat "$WG_KEY")"
WG_CONF="$CFG_DIR/wg0.conf"
cat > "$WG_CONF" <<EOF
[Interface]
PrivateKey = ${PRIV_WG}
Address = ${IP_WG}/32

[Peer]
PublicKey = ${SRV_PUB}
Endpoint = ${EP_IP}:${EP_PORT}
AllowedIPs = 10.10.0.0/24
PersistentKeepalive = 25
EOF
chmod 600 "$WG_CONF"

SSH_CFG="$HOME/.ssh/config"
touch "$SSH_CFG"
chmod 600 "$SSH_CFG"
if ! grep -q "^Host pc-casa$" "$SSH_CFG"; then
  cat >> "$SSH_CFG" <<EOF

Host pc-casa
    HostName 10.10.0.1
    User ${USUARIO}
    IdentityFile ${SSH_KEY}
EOF
fi

echo ""
echo "=== VINCULADO CORRECTAMENTE ==="
echo "Nombre:       $NOMBRE"
echo "IP WireGuard: $IP_WG"
echo "Perfil WG:    $WG_CONF"
echo "Alias SSH:    ssh pc-casa"
echo ""
echo "Siguiente paso (con permisos de administrador):"
echo "  sudo cp '$WG_CONF' /etc/wireguard/wg0.conf && sudo chmod 600 /etc/wireguard/wg0.conf && sudo wg-quick up wg0"
echo "  ssh pc-casa"
