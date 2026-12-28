#!/usr/bin/env bash
# Sends the server-mode heartbeat to the Worker and syncs new WG + SSH peers.
set -euo pipefail

BASE="$(cd "$(dirname "$0")/.." && pwd)"
SECRETS="$BASE/secrets"
WG_CONF="/etc/wireguard/wg0.conf"
WG_PUB="/etc/wireguard/server.pub"
USER_NAME="${WOL_USER:-hagans}"

URL="$(tr -d '[:space:]' < "$SECRETS/url")"
URL="${URL%/}"
KEY="$(tr -d '[:space:]' < "$SECRETS/read_key")"

request() {
  local method="$1" endpoint="$2" data="${3:-}"
  if [[ -n "$data" ]]; then
    curl -fsS --max-time 15 -X "$method" \
      -H "Authorization: Bearer $KEY" \
      -H "Content-Type: application/json" \
      -d "$data" \
      "$endpoint"
  else
    curl -fsS --max-time 15 -X "$method" \
      -H "Authorization: Bearer $KEY" \
      "$endpoint"
  fi
}

ensure_wg_peer() {
  local wg_pub="$1" wg_ip="$2" name="$3"
  if [[ ! -f "$WG_CONF" ]]; then
    echo "Warning: $WG_CONF does not exist" >&2
    return 1
  fi
  if grep -Fq "$wg_pub" "$WG_CONF"; then
    return 1
  fi
  printf '\n# %s (auto)\n[Peer]\nPublicKey = %s\nAllowedIPs = %s/32\n' \
    "$name" "$wg_pub" "$wg_ip" >> "$WG_CONF"
  chmod 600 "$WG_CONF"
  return 0
}

reload_wg() {
  local stripped
  stripped="$(wg-quick strip wg0)"
  wg syncconf wg0 /dev/stdin <<< "$stripped"
}

ensure_ssh_key() {
  local ssh_pub="$1"
  local home_dir ssh_dir auth
  home_dir="$(getent passwd "$USER_NAME" | cut -d: -f6)"
  [[ -n "$home_dir" ]] || { echo "User not found: $USER_NAME" >&2; return 1; }
  ssh_dir="$home_dir/.ssh"
  auth="$ssh_dir/authorized_keys"

  install -d -m 700 -o "$USER_NAME" -g "$USER_NAME" "$ssh_dir"
  if [[ -f "$auth" ]] && grep -Fxq "$ssh_pub" "$auth"; then
    return 0
  fi

  if [[ -s "$auth" && "$(tail -c1 "$auth" | wc -l)" -eq 0 ]]; then
    printf '\n' >> "$auth"
  fi
  printf '%s\n' "$ssh_pub" >> "$auth"
  chmod 600 "$auth"
  chown "$USER_NAME:$USER_NAME" "$auth"
}

if [[ -f "$WG_PUB" ]]; then
  pub_val="$(tr -d '\r\n' < "$WG_PUB")"
  hb_payload="$(jq -nc --arg p "$pub_val" '{wg_pub: $p}')"
else
  hb_payload='{}'
fi

request POST "$URL/pc/heartbeat" "$hb_payload" >/dev/null

pending_json="$(request GET "$URL/pair/pending")"
peer_count="$(jq -r '.peers | length' <<< "$pending_json")"
if [[ "$peer_count" -eq 0 ]]; then
  exit 0
fi

wg_changed=false
confirmed_ids=()

while IFS= read -r peer; do
  id="$(jq -r '.id' <<< "$peer")"
  wg_pub="$(jq -r '.wg_pub' <<< "$peer" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
  wg_ip="$(jq -r '.wg_ip' <<< "$peer" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
  ssh_pub="$(jq -r '.ssh_pub' <<< "$peer" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
  name="$(jq -r '.name // "client"' <<< "$peer" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"

  if ensure_wg_peer "$wg_pub" "$wg_ip" "$name"; then
    wg_changed=true
  fi
  if ensure_ssh_key "$ssh_pub"; then
    confirmed_ids+=("$id")
  else
    echo "Error applying peer $id" >&2
  fi
done < <(jq -c '.peers[]' <<< "$pending_json")

if [[ "$wg_changed" == true ]]; then
  reload_wg
fi

if [[ "${#confirmed_ids[@]}" -gt 0 ]]; then
  ids_json="$(printf '%s\n' "${confirmed_ids[@]}" | jq -s '{ids: map(tonumber)}')"
  request POST "$URL/pair/confirm" "$ids_json" >/dev/null
  echo "Synced ${#confirmed_ids[@]} peer(s): ${confirmed_ids[*]}"
fi
