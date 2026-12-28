#!/usr/bin/env bash
# Prepara usb/: la imagen de la SD con todo dentro, Rufus, la prueba y las instrucciones.
# No necesita root. Las variables URL, CLAVE y SALIDA solo se cambian para probar.
set -euo pipefail
cd "$(dirname "$0")/.."
source config.sh

FECHA=2026-12-25
NOMBRE=$FECHA-raspios-trixie-armhf-lite.img
SHA_XZ=71b0ba71ecd41671408dae5874a542b4c08eca36aa3fd3c21fb0578a7ca819a5
RUFUS=rufus-4.16
SHA_RUFUS=8351a56c134aa6dd26a930d702cc3fd57f11ef90b17e55a8de960d5a73d46cfc
SHA_RUFUS_X86=bf7375002ba867327d86c32839cff8dd7dd798853ac750a918312ccdcc3bd86a

D=build/descargas
mkdir -p $D
bajar() { # archivo, dirección, sha256
  [[ -f $D/$1 ]] || curl -fL --progress-bar -o "$D/$1" "$2"
  echo "$3  $D/$1" | sha256sum -c --quiet
}
bajar $NOMBRE.xz "https://downloads.raspberrypi.com/raspios_lite_armhf/images/raspios_lite_armhf-$FECHA/$NOMBRE.xz" $SHA_XZ

umask 077
T=$(mktemp -d build/imagen.XXXX)
trap 'rm -rf "$T"' EXIT
IMG=$T/wol-pi.img
xz -dkc -T0 "$D/$NOMBRE.xz" > "$IMG"
read -r BOOT RAIZ TAM < <(sfdisk -J "$IMG" | python3 -c '
import json, sys
a, b = json.load(sys.stdin)["partitiontable"]["partitions"]
print(a["start"] * 512, b["start"] * 512, b["size"] * 512)')

if [[ -z ${URL:-} ]]; then
  URL=$(cat secretos/url)
  CLAVE=$(cat secretos/lectura)
fi
export URL CLAVE MAC_PC
python3 -c '
import json, os
e = os.environ
print(json.dumps({"url": e["URL"], "clave": e["CLAVE"], "mac": e["MAC_PC"]}))' > "$T/config.json"

# Partición de Linux: el script, su configuración y el servicio.
dd if="$IMG" of="$T/raiz" bs=4M iflag=skip_bytes,count_bytes skip="$RAIZ" count="$TAM" status=none
S=/etc/systemd/system
cat > "$T/ordenes" <<F
mkdir /usr/local/lib/wol
write pi/wol.py /usr/local/lib/wol/wol.py
mkdir /etc/wol
write $T/config.json /etc/wol/config.json
write pi/wol.service $S/wol.service
symlink $S/multi-user.target.wants/wol.service $S/wol.service
rm $S/multi-user.target.wants/userconfig.service
symlink $S/userconfig.service /dev/null
sif /usr/local/lib/wol mode 040755
sif /usr/local/lib/wol/wol.py mode 0100644
sif /etc/wol mode 040700
sif /etc/wol/config.json mode 0100600
sif $S/wol.service mode 0100644
F
for f in /usr/local/lib/wol /usr/local/lib/wol/wol.py /etc/wol /etc/wol/config.json $S/wol.service \
  $S/multi-user.target.wants/wol.service $S/userconfig.service; do
  printf 'sif %s uid 0\nsif %s gid 0\n' $f $f >> "$T/ordenes"
done
debugfs -w -f "$T/ordenes" "$T/raiz" > "$T/salida" 2>&1

# debugfs no avisa con su código de salida: se comprueba lo que ha quedado dentro.
e2fsck -fn "$T/raiz" >/dev/null 2>&1 || { echo "El sistema de archivos ha quedado mal" >&2; exit 1; }
igual() {
  debugfs -R "cat $2" "$T/raiz" 2>/dev/null | cmp -s - "$1" || { echo "No ha quedado bien $2" >&2; exit 1; }
}
igual pi/wol.py /usr/local/lib/wol/wol.py
igual "$T/config.json" /etc/wol/config.json
igual pi/wol.service $S/wol.service
debugfs -R "stat $S/multi-user.target.wants/wol.service" "$T/raiz" 2>/dev/null | grep -q "$S/wol.service"
debugfs -R "stat $S/userconfig.service" "$T/raiz" 2>/dev/null | grep -q /dev/null
dd if="$T/raiz" of="$IMG" bs=4M oflag=seek_bytes seek="$RAIZ" conv=notrunc status=none

# Partición de arranque: SSH solo con la clave de este PC (secretos/pi_ssh).
python3 - "$T/user-data" <<'P'
import sys
from pathlib import Path
clave = Path("secretos/pi_ssh.pub").read_text().strip()
Path(sys.argv[1]).write_text(Path("pi/user-data").read_text().replace("@CLAVE_SSH@", clave))
P
: > "$T/ssh"
mcopy -o -i "$IMG@@$BOOT" "$T/user-data" ::/user-data
mcopy -o -i "$IMG@@$BOOT" "$T/ssh" ::/ssh

if [[ -n ${SALIDA:-} ]]; then
  mv "$IMG" "$SALIDA"
  echo "Imagen de prueba en $SALIDA"
  exit
fi

R=https://github.com/pbatard/rufus/releases/download/v4.16
bajar $RUFUS.exe $R/$RUFUS.exe $SHA_RUFUS
bajar ${RUFUS}_x86.exe $R/${RUFUS}_x86.exe $SHA_RUFUS_X86
rm -rf usb
mkdir -p usb
echo "Comprimiendo la imagen…"
xz -T0 -6 -c "$IMG" > usb/wol-pi.img.xz
xz -t usb/wol-pi.img.xz
cp $D/$RUFUS.exe usb/${RUFUS}p.exe # la «p» lo hace portátil
cp $D/${RUFUS}_x86.exe usb/${RUFUS}_x86p.exe
# Para Windows: UTF-8 con BOM y fines de línea CRLF.
python3 - <<'P'
import os
from pathlib import Path
for nombre in ("LEEME.txt", "probar-wol.ps1", "probar-wol.cmd"):
    texto = Path("windows", nombre).read_text().replace("@MAC@", os.environ["MAC_PC"])
    cod = "ascii" if nombre.endswith(".cmd") else "utf-8-sig"
    Path("usb", nombre).write_text(texto, encoding=cod, newline="\r\n")
P
ls -lh usb
