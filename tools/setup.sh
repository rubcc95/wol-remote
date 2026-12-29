#!/usr/bin/env bash
# Unified setup for wol-remote (idempotent):
#   As the invoking regular user (via sudo -u $SUDO_USER -H):
#     - Generates secrets/ (read_key, admin_key, pi_ssh) if missing
#     - Checks Worker, creates D1 if wrangler.jsonc has PENDING, applies migrations
#     - Deploys Worker and uploads READ_KEY / ADMIN_KEY secrets
#     - Saves secrets/url (still read by tools/pc-sync.sh and tools/image.sh)
#   As root:
#     - Installs wireguard-tools and tmux
#     - Configures WireGuard (wg0) + client profiles (remote-pc.conf / mobile.conf)
#     - Configures UFW (port 51820/udp and wg0 traffic)
#     - Hardens SSH (public key only, no root) + ssh-keygen -A
#     - Enables linger (opencode-server in server mode only)
#     - Installs wol-pc-sync.service / wol-pc-sync.timer
#     - Configures Limine: Server (multi-user.target) default + /Desktop entry
#     - Sends initial heartbeat and sync
#
# Prerequisite (once, as your normal user): cd worker && bunx wrangler login
#
# Usage:
#   sudo bash tools/setup.sh [worker-url]    # full setup
#   sudo bash tools/setup.sh --limine-only   # refresh Limine after kernel update
set -euo pipefail

if [[ $EUID -ne 0 || -z "${SUDO_USER:-}" || "$SUDO_USER" == "root" ]]; then
  echo "Run this script with sudo from a regular user account: sudo bash $0 [worker-url|--limine-only]" >&2
  exit 1
fi

LIMINE_ONLY=false
ARG_URL=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --limine-only)
      LIMINE_ONLY=true
      shift
      ;;
    -h|--help)
      echo "Usage: sudo bash $0 [worker-url] | --limine-only"
      exit 0
      ;;
    https://*|http://*)
      ARG_URL="${1%/}"
      shift
      ;;
    *)
      echo "Unknown option or invalid URL: $1" >&2
      echo "Usage: sudo bash $0 [worker-url] | --limine-only" >&2
      exit 1
      ;;
  esac
done

USER_NAME="$SUDO_USER"
PROJECT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
SECRETS_DIR="$PROJECT_DIR/secrets"
WG_CLIENTS_DIR="$SECRETS_DIR/wireguard"
WG_PORT=51820

as_user() {
  sudo -u "$USER_NAME" -H "$@"
}

configure_limine() {
  local limine_default="/etc/default/limine"
  local limine_conf="/boot/limine.conf"
  local backup_suffix=".bak.$(date +%Y%m%d-%H%M%S)"

  if [[ ! -f "$limine_default" || ! -f "$limine_conf" ]]; then
    echo "Could not find $limine_default or $limine_conf." >&2
    exit 1
  fi

  cp -a "$limine_default" "${limine_default}${backup_suffix}"
  cp -a "$limine_conf" "${limine_conf}${backup_suffix}"
  echo "==> Limine: backups created with suffix ${backup_suffix}"

  if ! grep -q 'systemd\.unit=multi-user\.target' "$limine_default"; then
    printf '\nKERNEL_CMDLINE[default]+=" systemd.unit=multi-user.target"\n' >> "$limine_default"
    echo "==> Limine: added systemd.unit=multi-user.target to $limine_default"
  else
    echo "==> Limine: $limine_default already includes systemd.unit=multi-user.target"
  fi

  if command -v limine-update >/dev/null 2>&1; then
    echo "==> Limine: running limine-update..."
    limine-update
  else
    echo "Warning: limine-update not found; skipping regeneration." >&2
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
    raise SystemExit("Entry //linux-cachyos not found in /boot/limine.conf")

block = m.group(1)
fields = {}
for name in ("protocol", "module_path", "path", "cmdline"):
    fm = re.search(rf"^[ \t]*{name}:\s*(.+?)\s*$", block, re.MULTILINE)
    if fm:
        fields[name] = fm.group(1).strip()

for req in ("protocol", "module_path", "path", "cmdline"):
    if req not in fields:
        raise SystemExit(f"Missing field '{req}:' in //linux-cachyos")

desk_cmd = re.sub(r"\bsystemd\.unit=\S+", "", fields["cmdline"]).strip()
desk_cmd = re.sub(r"\s{2,}", " ", desk_cmd) + " systemd.unit=graphical.target"

marker_start = "# BEGIN wol-remote Desktop"
marker_end = "# END wol-remote Desktop"
text = re.sub(
    rf"\n?{re.escape(marker_start)}.*?{re.escape(marker_end)}\n?",
    "\n",
    text,
    flags=re.DOTALL,
)

entry = (
    f"\n{marker_start}\n"
    "/Desktop\n"
    "  comment: Graphical boot (no OpenCode server or Worker heartbeats)\n"
    f"  protocol: {fields['protocol']}\n"
    f"  module_path: {fields['module_path']}\n"
    f"  path: {fields['path']}\n"
    f"  cmdline: {desk_cmd}\n"
    f"{marker_end}\n"
)

text = text.rstrip() + "\n" + entry
with open(path, "w", encoding="utf-8") as f:
    f.write(text)

print("==> /boot/limine.conf updated:")
print("    timeout: 5, quiet: no, remember_last_entry: no, default_entry: 2")
print(f"    /Desktop -> cmdline: {desk_cmd}")
PY
}

if [[ "$LIMINE_ONLY" == true ]]; then
  configure_limine
  exit 0
fi

echo "==> 1. Generating local keys in secrets/ (as ${USER_NAME})..."
as_user bash -c '
  set -euo pipefail
  umask 077
  mkdir -p "$1"
  for name in read_key admin_key; do
    [[ -s "$1/$name" ]] || openssl rand -hex 24 | tr -d "\n" > "$1/$name"
  done
  [[ -s "$1/pi_ssh" ]] || ssh-keygen -q -t ed25519 -N "" -C wol-remote -f "$1/pi_ssh"
  echo "    Keys ready in $1/"
' _ "$SECRETS_DIR"

echo "==> 2. Checking, migrating, deploying Worker & uploading secrets (as ${USER_NAME})..."
DEPLOY_URL="$(as_user bash -c '
  set -euo pipefail
  cd "$1/worker"
  bun install --frozen-lockfile >&2
  bun run check >&2

  if grep -q PENDING wrangler.jsonc; then
    id=$(bunx wrangler d1 list --json | python3 -c "
import json, sys
print(next((d[\"uuid\"] for d in json.load(sys.stdin) if d[\"name\"] == \"wol\"), \"\"))")
    if [[ -z $id ]]; then
      bunx wrangler d1 create wol </dev/null >&2
      id=$(bunx wrangler d1 list --json | python3 -c "
import json, sys
print(next(d[\"uuid\"] for d in json.load(sys.stdin) if d[\"name\"] == \"wol\"))")
    fi
    sed -i "s/PENDING/$id/" wrangler.jsonc
  fi

  CI=1 bunx wrangler d1 migrations apply wol --remote >&2
  output=$(bunx wrangler deploy </dev/null | tee /dev/stderr)
  bunx wrangler secret put READ_KEY < "$2/read_key" >&2
  bunx wrangler secret put ADMIN_KEY < "$2/admin_key" >&2

  grep -oE "https://[a-z0-9.-]+\.workers\.dev" <<<"$output" | head -1 || true
' _ "$PROJECT_DIR" "$SECRETS_DIR")"

if [[ -n "$ARG_URL" ]]; then
  WORKER_URL="$ARG_URL"
elif [[ -n "$DEPLOY_URL" ]]; then
  WORKER_URL="${DEPLOY_URL%/}"
else
  echo "Could not determine Worker URL. Pass it as an argument: sudo bash $0 https://your-worker.workers.dev" >&2
  exit 1
fi

as_user bash -c 'umask 077; printf "%s" "$1" > "$2/url"' _ "$WORKER_URL" "$SECRETS_DIR"
echo "    Worker URL: ${WORKER_URL}"

echo "==> 3. Installing wireguard-tools and tmux..."
pacman -S --needed --noconfirm wireguard-tools tmux

echo "==> 4. Fetching current public IP from Worker (or fallback)..."
ADMIN_KEY="$(cat "$SECRETS_DIR/admin_key")"
PUBLIC_IP="$(curl -fsS -H "Authorization: Bearer $ADMIN_KEY" "$WORKER_URL/ip" | sed -n 's/.*"ip"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' || true)"
if [[ -z "$PUBLIC_IP" ]]; then
  PUBLIC_IP="$(curl -4 -fsS --max-time 5 https://ifconfig.me)"
fi
echo "    Initial endpoint: ${PUBLIC_IP}:${WG_PORT}"

echo "==> 5. Configuring WireGuard (/etc/wireguard/wg0.conf)..."
install -d -m 700 /etc/wireguard
install -d -m 700 -o "$USER_NAME" -g "$USER_NAME" "$WG_CLIENTS_DIR"

umask 077
if [[ ! -f /etc/wireguard/server.key ]]; then
  wg genkey | tee /etc/wireguard/server.key | wg pubkey > /etc/wireguard/server.pub
fi
if [[ ! -f "$WG_CLIENTS_DIR/remote-pc.key" ]]; then
  wg genkey | tee "$WG_CLIENTS_DIR/remote-pc.key" | wg pubkey > "$WG_CLIENTS_DIR/remote-pc.pub"
fi
if [[ ! -f "$WG_CLIENTS_DIR/mobile.key" ]]; then
  wg genkey | tee "$WG_CLIENTS_DIR/mobile.key" | wg pubkey > "$WG_CLIENTS_DIR/mobile.pub"
fi

SRV_PRIV="$(cat /etc/wireguard/server.key)"
SRV_PUB="$(cat /etc/wireguard/server.pub)"
PC_PRIV="$(cat "$WG_CLIENTS_DIR/remote-pc.key")"
PC_PUB="$(cat "$WG_CLIENTS_DIR/remote-pc.pub")"
MOB_PRIV="$(cat "$WG_CLIENTS_DIR/mobile.key")"
MOB_PUB="$(cat "$WG_CLIENTS_DIR/mobile.pub")"

cat > /etc/wireguard/wg0.conf <<EOF
[Interface]
Address = 10.10.0.1/24
ListenPort = ${WG_PORT}
PrivateKey = ${SRV_PRIV}

# Remote PC
[Peer]
PublicKey = ${PC_PUB}
AllowedIPs = 10.10.0.2/32

# Mobile
[Peer]
PublicKey = ${MOB_PUB}
AllowedIPs = 10.10.0.3/32
EOF
chmod 600 /etc/wireguard/wg0.conf

cat > "$WG_CLIENTS_DIR/remote-pc.conf" <<EOF
[Interface]
PrivateKey = ${PC_PRIV}
Address = 10.10.0.2/32

[Peer]
PublicKey = ${SRV_PUB}
Endpoint = ${PUBLIC_IP}:${WG_PORT}
AllowedIPs = 10.10.0.0/24
PersistentKeepalive = 25
EOF

cat > "$WG_CLIENTS_DIR/mobile.conf" <<EOF
[Interface]
PrivateKey = ${MOB_PRIV}
Address = 10.10.0.3/32

[Peer]
PublicKey = ${SRV_PUB}
Endpoint = ${PUBLIC_IP}:${WG_PORT}
AllowedIPs = 10.10.0.0/24
PersistentKeepalive = 25
EOF

chown -R "$USER_NAME:$USER_NAME" "$WG_CLIENTS_DIR"
chmod 600 "$WG_CLIENTS_DIR"/*.key "$WG_CLIENTS_DIR"/*.conf

echo "==> 6. Enabling wg-quick@wg0..."
systemctl enable --now wg-quick@wg0

echo "==> 7. Configuring UFW rules (port ${WG_PORT}/udp and wg0 traffic)..."
ufw allow "${WG_PORT}/udp" comment 'WireGuard'
ufw allow in on wg0 comment 'WireGuard private network'
ufw status numbered

echo "==> 8. SSH host keys, hardening, and enabling sshd..."
ssh-keygen -A
install -d -m 755 /etc/ssh/sshd_config.d
cat > /etc/ssh/sshd_config.d/99-remote.conf <<EOF
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin no
EOF
sshd -t
systemctl enable --now sshd

echo "==> 9. Allowing remote shutdown via polkit for ${USER_NAME}..."
[[ -d /etc/polkit-1/rules.d ]] || install -d -m 750 /etc/polkit-1/rules.d
cat > /etc/polkit-1/rules.d/50-wol-remote-shutdown.rules <<EOF
polkit.addRule(function(action, subject) {
  if ((action.id == "org.freedesktop.login1.power-off" ||
       action.id == "org.freedesktop.login1.power-off-multiple-sessions" ||
       action.id == "org.freedesktop.login1.power-off-ignore-inhibit") &&
      subject.user == "${USER_NAME}") {
    return polkit.Result.YES;
  }
});
EOF
chmod 644 /etc/polkit-1/rules.d/50-wol-remote-shutdown.rules

echo "==> 10. Enabling linger for ${USER_NAME} (opencode-server in server mode only)..."
loginctl enable-linger "$USER_NAME"

echo "==> 11. Installing wol-pc-sync.service and wol-pc-sync.timer..."
install -m 644 "$PROJECT_DIR/tools/wol-pc-sync.service" /etc/systemd/system/wol-pc-sync.service
install -m 644 "$PROJECT_DIR/tools/wol-pc-sync.timer" /etc/systemd/system/wol-pc-sync.timer
systemctl daemon-reload
systemctl enable wol-pc-sync.timer

echo "==> 12. Configuring Limine (Server default + /Desktop)..."
configure_limine

echo "==> 13. Sending initial heartbeat and sync..."
WOL_USER="$USER_NAME" bash "$PROJECT_DIR/tools/pc-sync.sh" || echo "(Warning: could not send heartbeat right now)"

echo ""
echo "=== DONE ==="
echo "Worker URL:        ${WORKER_URL}"
echo "Remote PC profile: $WG_CLIENTS_DIR/remote-pc.conf"
echo "Mobile profile:    $WG_CLIENTS_DIR/mobile.conf"
echo "To refresh /Desktop after a kernel update:"
echo "  sudo bash $0 --limine-only"
echo ""
echo "QR for the official WireGuard mobile app:"
if command -v qrencode >/dev/null; then
  qrencode -t ansiutf8 < "$WG_CLIENTS_DIR/mobile.conf"
else
  echo "(Install qrencode to print the QR code in terminal)"
fi
