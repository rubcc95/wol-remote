#!/usr/bin/env bash
# Prepares usb/: the SD card image with everything bundled, Rufus, WoL test, and instructions.
# Does not require root. URL, KEY, MAC_PC, and OUTPUT can be overridden for testing.
# Usage: tools/image.sh [mac-address]
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  echo "Usage: tools/image.sh [mac-address]"
  exit 0
fi

if [[ $# -gt 1 ]]; then
  echo "Usage: tools/image.sh [mac-address]" >&2
  exit 1
fi

if [[ -n "${1:-}" ]]; then
  MAC_PC="$1"
elif [[ -z "${MAC_PC:-}" ]]; then
  DEFAULT_IFACE="$(ip route show default 2>/dev/null | awk '{print $5; exit}')"
  if [[ -n "$DEFAULT_IFACE" && -r "/sys/class/net/$DEFAULT_IFACE/address" ]]; then
    MAC_PC="$(tr -d '[:space:]' < "/sys/class/net/$DEFAULT_IFACE/address")"
    echo "Auto-detected MAC from $DEFAULT_IFACE: $MAC_PC"
  fi
fi

if [[ -z "${MAC_PC:-}" ]]; then
  echo "Could not auto-detect target MAC. Pass it as an argument: tools/image.sh AA:BB:CC:DD:EE:FF" >&2
  exit 1
fi

if [[ ! "$MAC_PC" =~ ^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$ ]]; then
  echo "Invalid MAC address: $MAC_PC" >&2
  exit 1
fi
MAC_PC="${MAC_PC,,}"
MAC_PC="${MAC_PC//-/:}"
echo "Target PC MAC: $MAC_PC"

DATE=2026-12-25
IMAGE_NAME=$DATE-raspios-trixie-armhf-lite.img
SHA_XZ=71b0ba71ecd41671408dae5874a542b4c08eca36aa3fd3c21fb0578a7ca819a5
RUFUS=rufus-4.16
SHA_RUFUS=8351a56c134aa6dd26a930d702cc3fd57f11ef90b17e55a8de960d5a73d46cfc
SHA_RUFUS_X86=bf7375002ba867327d86c32839cff8dd7dd798853ac750a918312ccdcc3bd86a

DL_DIR=build/downloads
mkdir -p "$DL_DIR"
download() { # filename, url, sha256
  [[ -f $DL_DIR/$1 ]] || curl -fL --progress-bar -o "$DL_DIR/$1" "$2"
  echo "$3  $DL_DIR/$1" | sha256sum -c --quiet
}
download "$IMAGE_NAME.xz" "https://downloads.raspberrypi.com/raspios_lite_armhf/images/raspios_lite_armhf-$DATE/$IMAGE_NAME.xz" "$SHA_XZ"

umask 077
TMP=$(mktemp -d build/image.XXXX)
trap 'rm -rf "$TMP"' EXIT
IMG=$TMP/wol-pi.img
xz -dkc -T0 "$DL_DIR/$IMAGE_NAME.xz" > "$IMG"
read -r BOOT ROOT_OFF ROOT_SIZE < <(sfdisk -J "$IMG" | python3 -c '
import json, sys
a, b = json.load(sys.stdin)["partitiontable"]["partitions"]
print(a["start"] * 512, b["start"] * 512, b["size"] * 512)')

if [[ -z ${URL:-} ]]; then
  URL=$(cat secrets/url)
  KEY=$(cat secrets/read_key)
fi
export URL KEY MAC_PC
python3 -c '
import json, os
e = os.environ
print(json.dumps({"url": e["URL"], "key": e["KEY"], "mac": e["MAC_PC"]}))' > "$TMP/config.json"

# Linux partition: script, config, and systemd service.
dd if="$IMG" of="$TMP/root" bs=4M iflag=skip_bytes,count_bytes skip="$ROOT_OFF" count="$ROOT_SIZE" status=none
SVC_DIR=/etc/systemd/system
cat > "$TMP/cmds" <<F
mkdir /usr/local/lib/wol
write pi/wol.py /usr/local/lib/wol/wol.py
mkdir /etc/wol
write $TMP/config.json /etc/wol/config.json
write pi/wol.service $SVC_DIR/wol.service
symlink $SVC_DIR/multi-user.target.wants/wol.service $SVC_DIR/wol.service
rm $SVC_DIR/multi-user.target.wants/userconfig.service
symlink $SVC_DIR/userconfig.service /dev/null
sif /usr/local/lib/wol mode 040755
sif /usr/local/lib/wol/wol.py mode 0100644
sif /etc/wol mode 040700
sif /etc/wol/config.json mode 0100600
sif $SVC_DIR/wol.service mode 0100644
F
for f in /usr/local/lib/wol /usr/local/lib/wol/wol.py /etc/wol /etc/wol/config.json "$SVC_DIR/wol.service" \
  "$SVC_DIR/multi-user.target.wants/wol.service" "$SVC_DIR/userconfig.service"; do
  printf 'sif %s uid 0\nsif %s gid 0\n' "$f" "$f" >> "$TMP/cmds"
done
debugfs -w -f "$TMP/cmds" "$TMP/root" > "$TMP/out" 2>&1

# debugfs does not signal failures via exit code: verify contents explicitly.
e2fsck -fn "$TMP/root" >/dev/null 2>&1 || { echo "Filesystem check failed" >&2; exit 1; }
matches() {
  debugfs -R "cat $2" "$TMP/root" 2>/dev/null | cmp -s - "$1" || { echo "Mismatch for $2" >&2; exit 1; }
}
matches pi/wol.py /usr/local/lib/wol/wol.py
matches "$TMP/config.json" /etc/wol/config.json
matches pi/wol.service "$SVC_DIR/wol.service"
debugfs -R "stat $SVC_DIR/multi-user.target.wants/wol.service" "$TMP/root" 2>/dev/null | grep -q "$SVC_DIR/wol.service"
debugfs -R "stat $SVC_DIR/userconfig.service" "$TMP/root" 2>/dev/null | grep -q /dev/null
dd if="$TMP/root" of="$IMG" bs=4M oflag=seek_bytes seek="$ROOT_OFF" conv=notrunc status=none

# Boot partition: SSH enabled with this PC's key only (secrets/pi_ssh).
python3 - "$TMP/user-data" <<'P'
import sys
from pathlib import Path
key = Path("secrets/pi_ssh.pub").read_text().strip()
Path(sys.argv[1]).write_text(Path("pi/user-data").read_text().replace("@SSH_KEY@", key))
P
: > "$TMP/ssh"
mcopy -o -i "$IMG@@$BOOT" "$TMP/user-data" ::/user-data
mcopy -o -i "$IMG@@$BOOT" "$TMP/ssh" ::/ssh

if [[ -n ${OUTPUT:-} ]]; then
  mv "$IMG" "$OUTPUT"
  echo "Test image written to $OUTPUT"
  exit
fi

RUFUS_URL=https://github.com/pbatard/rufus/releases/download/v4.16
download "$RUFUS.exe" "$RUFUS_URL/$RUFUS.exe" "$SHA_RUFUS"
download "${RUFUS}_x86.exe" "$RUFUS_URL/${RUFUS}_x86.exe" "$SHA_RUFUS_X86"
rm -rf usb
mkdir -p usb
echo "Compressing image..."
xz -T0 -6 -c "$IMG" > usb/wol-pi.img.xz
xz -t usb/wol-pi.img.xz
cp "$DL_DIR/$RUFUS.exe" "usb/${RUFUS}p.exe" # "p" marks portable mode
cp "$DL_DIR/${RUFUS}_x86.exe" "usb/${RUFUS}_x86p.exe"
# For Windows: UTF-8 with BOM and CRLF line endings.
python3 - <<'P'
import os
from pathlib import Path
for name in ("README.txt", "test-wol.ps1", "test-wol.cmd"):
    text = Path("windows", name).read_text().replace("@MAC@", os.environ["MAC_PC"])
    enc = "ascii" if name.endswith(".cmd") else "utf-8-sig"
    Path("usb", name).write_text(text, encoding=enc, newline="\r\n")
P
ls -lh usb
