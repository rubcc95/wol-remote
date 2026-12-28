#!/usr/bin/env python3
"""Consulta el Worker cada pocos segundos y enciende el PC cuando cambia el seq."""

import http.client
import json
import os
import socket
import sys
import time
from pathlib import Path
from urllib.parse import urlsplit

INTERVALO = 10  # segundos entre consultas
ESPERA_MAX = 60  # entre reintentos cuando falla la red
CADUCA = 600  # una orden más vieja no enciende el PC
TIMEOUT = 15


def avisar(texto):
    print(texto, flush=True)


def decidir(guardado, seq, edad):
    if guardado is None:
        return "primera"
    if seq == guardado:
        return "igual"
    return "caducada" if edad > CADUCA else "encender"


def paquete(mac):
    octetos = bytes.fromhex(mac.replace(":", "").replace("-", ""))
    if len(octetos) != 6:
        raise ValueError(f"MAC no válida: {mac}")
    return b"\xff" * 6 + octetos * 16


def despertar(mac, veces=5, pausa=1):
    datos = paquete(mac)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        for i in range(veces):
            if i:
                time.sleep(pausa)
            s.sendto(datos, ("255.255.255.255", 9))


class Worker:
    """Reutiliza la conexión: abrir una con HTTPS le cuesta bastante a una Pi 1."""

    def __init__(self, url, clave):
        partes = urlsplit(url)
        tipo = http.client.HTTPSConnection if partes.scheme == "https" else http.client.HTTPConnection
        self.con = tipo(partes.hostname, partes.port, timeout=TIMEOUT)
        self.cabeceras = {"Authorization": f"Bearer {clave}", "User-Agent": "wol-pi"}

    def _pedir(self):
        self.con.request("GET", "/seq", headers=self.cabeceras)
        respuesta = self.con.getresponse()
        cuerpo = respuesta.read()
        if respuesta.status != 200:
            raise ValueError(f"el Worker responde {respuesta.status}")
        datos = json.loads(cuerpo)
        return str(datos["seq"]), int(datos["edad"])

    def seq(self):
        reutilizada = self.con.sock is not None
        try:
            return self._pedir()
        except (OSError, http.client.HTTPException):
            self.con.close()
            if not reutilizada:
                raise
            # El otro lado había cerrado la conexión: se abre otra.
            return self._pedir()


def leer(archivo):
    try:
        return archivo.read_text().strip() or None
    except FileNotFoundError:
        return None


def guardar(archivo, seq):
    """Escritura completa o ninguna, por si se va la luz."""
    temporal = archivo.with_suffix(".tmp")
    with open(temporal, "w") as f:
        f.write(seq)
        f.flush()
        os.fsync(f.fileno())
    os.replace(temporal, archivo)


def paso(worker, archivo, mac):
    seq, edad = worker.seq()
    accion = decidir(leer(archivo), seq, edad)
    if accion == "igual":
        return
    if accion == "encender":
        despertar(mac)
        avisar("Orden de encendido enviada al PC")
    elif accion == "caducada":
        avisar(f"Orden ignorada: es de hace {edad} s")
    else:
        avisar("Primera consulta: queda preparada")
    guardar(archivo, seq)


def main():
    config = json.loads(Path(sys.argv[1]).read_text())
    archivo = Path(os.environ["STATE_DIRECTORY"]) / "seq"
    paquete(config["mac"])  # falla al arrancar si la MAC está mal
    worker = Worker(config["url"], config["clave"])
    espera, fallando = INTERVALO, False
    avisar("En marcha")
    while True:
        try:
            paso(worker, archivo, config["mac"])
            if fallando:
                avisar("Conexión recuperada")
            espera, fallando = INTERVALO, False
        except (OSError, http.client.HTTPException, ValueError, KeyError) as e:
            worker.con.close()
            if fallando:
                espera = min(espera * 2, ESPERA_MAX)
            else:
                avisar(f"Fallo, se reintenta: {e!r}")
            fallando = True
        time.sleep(espera)


if __name__ == "__main__":
    main()
