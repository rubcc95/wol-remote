#!/usr/bin/env bash
# Installs wolr (Vegadeo Remote CLI) on Linux from the latest GitHub release.
set -euo pipefail

REPO="${WOLR_REPO:-rubcc95/wol-remote}"
ASSET="wolr-linux-x86_64"
INSTALL_DIR="${WOLR_INSTALL_DIR:-$HOME/.local/bin}"
DEST="$INSTALL_DIR/wolr"
URL="https://github.com/${REPO}/releases/download/latest/${ASSET}"

if ! command -v curl >/dev/null 2>&1; then
  echo "Error: curl is required to download wolr." >&2
  exit 1
fi

mkdir -p "$INSTALL_DIR"
TMP_FILE="$(mktemp)"
trap 'rm -f "$TMP_FILE"' EXIT

echo "Downloading wolr from: $URL"
curl -fSL --progress-bar "$URL" -o "$TMP_FILE"
chmod +x "$TMP_FILE"
mv -f "$TMP_FILE" "$DEST"

echo "Installed successfully to: $DEST"

case ":$PATH:" in
  *":$INSTALL_DIR:"*)
    echo "Already in your PATH. Run: wolr --help"
    ;;
  *)
    echo ""
    echo "Notice: $INSTALL_DIR is not in your current PATH."
    echo "Add it by running (bash/zsh):"
    echo "  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc && source ~/.bashrc"
    echo "Or test it now with:"
    echo "  $DEST --help"
    ;;
esac
