#!/usr/bin/env bash
# Updates pi/wol.py on a running Raspberry Pi over SSH and restarts the wol service.
# Usage: tools/update-pi.sh [user@host]  (default: pi@wol-pi.local)
set -euo pipefail
cd "$(dirname "$0")/.."

HOST=${1:-pi@wol-pi.local}
KEY=secrets/pi_ssh
[[ -f $KEY ]] || { echo "Missing SSH key: $KEY" >&2; exit 1; }
[[ -f pi/wol.py ]] || { echo "Missing script: pi/wol.py" >&2; exit 1; }

echo "Running pi unit tests..."
(cd pi && python3 -m unittest)

echo "Uploading pi/wol.py to $HOST..."
scp -i "$KEY" pi/wol.py "$HOST:/tmp/wol.py"

echo "Installing and restarting wol service..."
ssh -i "$KEY" "$HOST" \
  'sudo install -m 644 -o root -g root /tmp/wol.py /usr/local/lib/wol/wol.py && rm -f /tmp/wol.py && sudo systemctl restart wol && systemctl is-active wol'
