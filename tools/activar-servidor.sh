#!/usr/bin/env bash
# Completa la activación del modo servidor (sshd, linger y timer wol-pc-sync).
# Ejecutar con: sudo bash tools/activar-servidor.sh
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "Ejecuta este script con sudo: sudo bash $0" >&2
  exit 1
fi

USUARIO="${SUDO_USER:-hagans}"
PROYECTO="$(cd "$(dirname "$0")/.." && pwd)"

echo "==> 1. Claves de host SSH y activación de sshd..."
ssh-keygen -A
sshd -t
systemctl enable --now sshd

echo "==> 2. Activando linger para ${USUARIO}..."
loginctl enable-linger "$USUARIO"

echo "==> 3. Instalando wol-pc-sync.service y wol-pc-sync.timer..."
install -m 644 "$PROYECTO/tools/wol-pc-sync.service" /etc/systemd/system/wol-pc-sync.service
install -m 644 "$PROYECTO/tools/wol-pc-sync.timer" /etc/systemd/system/wol-pc-sync.timer
systemctl daemon-reload
systemctl enable wol-pc-sync.timer

echo "==> 4. Enviando primer latido y sincronización (ahora mismo)..."
python3 "$PROYECTO/tools/pc-sync.py" || echo "(Aviso: no se pudo enviar el latido ahora mismo)"

echo ""
echo "=== LISTO ==="
echo "En el próximo arranque con 'systemd.unit=multi-user.target' arrancarán automáticamente:"
echo "  - wol-pc-sync.timer (latido cada 20 s + sync de peers WG/SSH)"
echo "  - opencode-server.service (usuario ${USUARIO})"
echo "  - wg-quick@wg0 + sshd"
