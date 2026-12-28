#!/usr/bin/env bash
# Genera las claves en secretos/ sin mostrarlas. Las que ya existen no se tocan.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
mkdir -p secretos
for n in lectura encendido; do
  [[ -s secretos/$n ]] || openssl rand -hex 24 | tr -d '\n' > "secretos/$n"
done
[[ -s secretos/pi_ssh ]] || ssh-keygen -q -t ed25519 -N '' -C wol-remote -f secretos/pi_ssh
echo "Claves listas en secretos/"
