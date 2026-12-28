#!/usr/bin/env bash
# Genera un QR de un solo uso para vincular un dispositivo de forma permanente.
# Una vez abierto el enlace, ese dispositivo queda vinculado y el código deja de servir.
set -euo pipefail
cd "$(dirname "$0")/../secretos"
command -v qrencode >/dev/null || { echo "Falta qrencode" >&2; exit 1; }
command -v curl >/dev/null || { echo "Falta curl" >&2; exit 1; }

url=$(cat url)
web_url="${WEB_URL:-https://rubcc95.github.io/wol-remote}"
resp=$(curl -sfS -X POST -H "Authorization: Bearer $(cat encendido)" "$url/invitar")
codigo=$(printf '%s' "$resp" | python3 -c 'import json, sys; print(json.load(sys.stdin)["codigo"])')
enlace="${web_url%/}/#invitar=${codigo}"
deeplink="wolremote://vincular?url=${url}&codigo=${codigo}"

printf '%s' "$enlace" | qrencode -t ANSIUTF8
echo "Web (iOS / navegador): $enlace"
echo "Android (deep link):   $deeplink"
echo "Código de un solo uso: al abrirlo, el dispositivo queda vinculado y este QR deja de servir."
