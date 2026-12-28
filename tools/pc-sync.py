#!/usr/bin/env python3
"""Envía el latido de modo servidor al Worker y sincroniza nuevos peers WG + SSH."""

import json
import os
import pwd
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

BASE = Path(__file__).resolve().parent.parent
SECRETOS = BASE / "secretos"
WG_CONF = Path("/etc/wireguard/wg0.conf")
WG_PUB = Path("/etc/wireguard/server.pub")
USUARIO = os.environ.get("WOL_USER", "hagans")


def leer_texto(ruta: Path) -> str:
    return ruta.read_text(encoding="utf-8").strip()


def peticion(url: str, clave: str, metodo: str = "GET", datos: dict | None = None) -> dict:
    body = json.dumps(datos).encode("utf-8") if datos is not None else None
    headers = {"Authorization": f"Bearer {clave}"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=body, headers=headers, method=metodo)
    with urllib.request.urlopen(req, timeout=15) as resp:
        raw = resp.read().decode("utf-8")
        return json.loads(raw) if raw else {}


def asegurar_peer_wg(peer: dict) -> bool:
    wg_pub = peer["wg_pub"].strip()
    ip_wg = peer["ip_wg"].strip()
    nombre = peer.get("nombre", "cliente").strip()
    if not WG_CONF.exists():
        print(f"Aviso: no existe {WG_CONF}", file=sys.stderr)
        return False

    actual = WG_CONF.read_text(encoding="utf-8")
    if wg_pub in actual:
        return False

    bloque = f"\n# {nombre} (auto)\n[Peer]\nPublicKey = {wg_pub}\nAllowedIPs = {ip_wg}/32\n"
    with WG_CONF.open("a", encoding="utf-8") as f:
        f.write(bloque)
    os.chmod(WG_CONF, 0o600)
    return True


def recargar_wg() -> None:
    strip = subprocess.run(
        ["wg-quick", "strip", "wg0"],
        check=True,
        capture_output=True,
        text=True,
    )
    subprocess.run(
        ["wg", "syncconf", "wg0", "/dev/stdin"],
        input=strip.stdout,
        check=True,
        text=True,
    )


def asegurar_ssh_key(ssh_pub: str) -> None:
    pw = pwd.getpwnam(USUARIO)
    ssh_dir = Path(pw.pw_dir) / ".ssh"
    auth = ssh_dir / "authorized_keys"
    ssh_dir.mkdir(mode=0o700, exist_ok=True)
    os.chown(ssh_dir, pw.pw_uid, pw.pw_gid)

    linea = ssh_pub.strip()
    existente = auth.read_text(encoding="utf-8") if auth.exists() else ""
    if linea in existente.splitlines():
        return

    with auth.open("a", encoding="utf-8") as f:
        if existente and not existente.endswith("\n"):
            f.write("\n")
        f.write(linea + "\n")
    os.chmod(auth, 0o600)
    os.chown(auth, pw.pw_uid, pw.pw_gid)


def main() -> int:
    url = leer_texto(SECRETOS / "url").rstrip("/")
    clave = leer_texto(SECRETOS / "lectura")

    payload: dict = {}
    if WG_PUB.exists():
        payload["wg_pub"] = leer_texto(WG_PUB)

    peticion(f"{url}/pc/latido", clave, metodo="POST", datos=payload)

    pendientes = peticion(f"{url}/vincular/pendientes", clave).get("peers", [])
    if not pendientes:
        return 0

    wg_cambiado = False
    confirmados: list[int] = []
    for peer in pendientes:
        try:
            if asegurar_peer_wg(peer):
                wg_cambiado = True
            asegurar_ssh_key(peer["ssh_pub"])
            confirmados.append(int(peer["id"]))
        except Exception as exc:
            print(f"Error aplicando peer {peer.get('id')}: {exc}", file=sys.stderr)

    if wg_cambiado:
        recargar_wg()

    if confirmados:
        peticion(f"{url}/vincular/confirmar", clave, metodo="POST", datos={"ids": confirmados})
        print(f"Sincronizados {len(confirmados)} peer(s): {confirmados}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except urllib.error.URLError as exc:
        print(f"Error de red con Worker: {exc}", file=sys.stderr)
        raise SystemExit(1)
