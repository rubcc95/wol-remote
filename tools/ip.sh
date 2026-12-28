#!/usr/bin/env bash
# Consulta la última IP pública de casa guardada por el Worker wol.
set -euo pipefail
cd "$(dirname "$0")/../secretos"
URL="$(cat url)"
CLAVE="$(cat encendido)"
curl -fsS -H "Authorization: Bearer $CLAVE" "$URL/ip"
echo
