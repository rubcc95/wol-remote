#!/usr/bin/env python3
"""Polls the Worker every few seconds and wakes the PC when seq changes."""

import http.client
import json
import os
import socket
import sys
import time
from pathlib import Path
from urllib.parse import urlsplit

INTERVAL = 10  # seconds between polls
MAX_BACKOFF = 60  # max seconds between retries on network failure
MAX_AGE = 600  # orders older than this do not wake the PC
TIMEOUT = 15


def log(text):
    print(text, flush=True)


def decide(saved, seq, age):
    if saved is None:
        return "initial"
    if seq == saved:
        return "same"
    return "expired" if age > MAX_AGE else "wake"


def magic_packet(mac):
    octets = bytes.fromhex(mac.replace(":", "").replace("-", ""))
    if len(octets) != 6:
        raise ValueError(f"Invalid MAC address: {mac}")
    return b"\xff" * 6 + octets * 16


def send_wake(mac, count=5, delay=1):
    data = magic_packet(mac)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        for i in range(count):
            if i:
                time.sleep(delay)
            s.sendto(data, ("255.255.255.255", 9))


class Worker:
    """Reuses the HTTPS connection: TLS handshakes are expensive on a Pi 1."""

    def __init__(self, url, key):
        parts = urlsplit(url)
        conn_type = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
        self.conn = conn_type(parts.hostname, parts.port, timeout=TIMEOUT)
        self.headers = {"Authorization": f"Bearer {key}", "User-Agent": "wol-pi"}

    def _fetch(self):
        self.conn.request("GET", "/seq", headers=self.headers)
        resp = self.conn.getresponse()
        body = resp.read()
        if resp.status != 200:
            raise ValueError(f"Worker returned HTTP {resp.status}")
        data = json.loads(body)
        return str(data["seq"]), int(data["edad"])

    def seq(self):
        reused = self.conn.sock is not None
        try:
            return self._fetch()
        except (OSError, http.client.HTTPException):
            self.conn.close()
            if not reused:
                raise
            # Peer closed the keep-alive connection: retry once on a fresh socket.
            return self._fetch()


def read_seq(path):
    try:
        return path.read_text().strip() or None
    except FileNotFoundError:
        return None


def write_seq(path, seq):
    """Atomic write so a power cut cannot corrupt the state file."""
    tmp = path.with_suffix(".tmp")
    with open(tmp, "w") as f:
        f.write(seq)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def step(worker, path, mac):
    seq, age = worker.seq()
    action = decide(read_seq(path), seq, age)
    if action == "same":
        return
    if action == "wake":
        send_wake(mac)
        log("Wake packet sent to PC")
    elif action == "expired":
        log(f"Ignored stale wake order ({age}s old)")
    else:
        log("Initial poll complete")
    write_seq(path, seq)


def main():
    config = json.loads(Path(sys.argv[1]).read_text())
    path = Path(os.environ["STATE_DIRECTORY"]) / "seq"
    magic_packet(config["mac"])  # fail fast on invalid MAC
    worker = Worker(config["url"], config.get("key") or config["clave"])
    delay, failing = INTERVAL, False
    log("Started")
    while True:
        try:
            step(worker, path, config["mac"])
            if failing:
                log("Connection restored")
            delay, failing = INTERVAL, False
        except (OSError, http.client.HTTPException, ValueError, KeyError) as e:
            worker.conn.close()
            if failing:
                delay = min(delay * 2, MAX_BACKOFF)
            else:
                log(f"Error, retrying: {e!r}")
            failing = True
        time.sleep(delay)


if __name__ == "__main__":
    main()
