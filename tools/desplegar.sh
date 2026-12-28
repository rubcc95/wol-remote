#!/usr/bin/env bash
# Publica el Worker y le da las claves. Se puede repetir sin problema.
# Antes, una sola vez: cd worker && bunx wrangler login
set -euo pipefail
cd "$(dirname "$0")/.."
tools/claves.sh
cd worker
bun install --frozen-lockfile
bun run check

if grep -q PENDIENTE wrangler.jsonc; then
  id=$(bunx wrangler d1 list --json | python3 -c '
import json, sys
print(next((d["uuid"] for d in json.load(sys.stdin) if d["name"] == "wol"), ""))')
  if [[ -z $id ]]; then
    bunx wrangler d1 create wol </dev/null
    id=$(bunx wrangler d1 list --json | python3 -c '
import json, sys
print(next(d["uuid"] for d in json.load(sys.stdin) if d["name"] == "wol"))')
  fi
  sed -i "s/PENDIENTE/$id/" wrangler.jsonc
fi

CI=1 bunx wrangler d1 migrations apply wol --remote
salida=$(bunx wrangler deploy </dev/null | tee /dev/stderr)
# Por la entrada estándar: así no salen en pantalla ni en la lista de procesos.
bunx wrangler secret put CLAVE_LECTURA < ../secretos/lectura
bunx wrangler secret put CLAVE_ENCENDIDO < ../secretos/encendido

url=$(grep -oE 'https://[a-z0-9.-]+\.workers\.dev' <<<"$salida" | head -1)
[[ -n $url ]] || { echo "No encuentro la dirección del Worker en la salida" >&2; exit 1; }
printf '%s' "$url" > ../secretos/url
echo "Publicado en $url"
