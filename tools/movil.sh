#!/usr/bin/env bash
# Muestra el QR para vincular un móvil. ENSEÑA LA CLAVE DE ENCENDIDO: ejecútalo solo en tu terminal.
set -euo pipefail
cd "$(dirname "$0")/../secretos"
command -v qrencode >/dev/null || { echo "Falta qrencode" >&2; exit 1; }
printf '%s/#%s' "$(cat url)" "$(cat encendido)" | qrencode -t ANSIUTF8
echo "Escanéalo con la cámara del móvil y ábrelo en Chrome."
