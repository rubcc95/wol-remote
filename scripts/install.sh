#!/usr/bin/env bash
# Instala wolr (CLI de Vegadeo Remote) en Linux desde la última release de GitHub.
set -euo pipefail

REPO="${WOLR_REPO:-rubcc95/wol-remote}"
ASSET="wolr-linux-x86_64"
INSTALL_DIR="${WOLR_INSTALL_DIR:-$HOME/.local/bin}"
DEST="$INSTALL_DIR/wolr"
URL="https://github.com/${REPO}/releases/download/latest/${ASSET}"

if ! command -v curl >/dev/null 2>&1; then
  echo "Error: se necesita curl para descargar wolr." >&2
  exit 1
fi

mkdir -p "$INSTALL_DIR"
TMP_FILE="$(mktemp)"
trap 'rm -f "$TMP_FILE"' EXIT

echo "Descargando wolr desde: $URL"
curl -fSL --progress-bar "$URL" -o "$TMP_FILE"
chmod +x "$TMP_FILE"
mv -f "$TMP_FILE" "$DEST"

echo "Instalado correctamente en: $DEST"

case ":$PATH:" in
  *":$INSTALL_DIR:"*)
    echo "Ya está en tu PATH. Ejecuta: wolr --help"
    ;;
  *)
    echo ""
    echo "Aviso: $INSTALL_DIR no está en tu PATH actual."
    echo "Añádelo ejecutando (bash/zsh):"
    echo "  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc && source ~/.bashrc"
    echo "O pruébalo ahora con:"
    echo "  $DEST --help"
    ;;
esac
