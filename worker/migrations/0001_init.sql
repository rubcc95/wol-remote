-- Unified initial schema for wol-remote (all timestamps are Unix milliseconds).

-- Single-row global state table.
CREATE TABLE state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  seq TEXT NOT NULL,
  seq_at INTEGER NOT NULL,
  seen_at INTEGER,
  ip TEXT,
  ip_at INTEGER,
  pc_seen_at INTEGER,
  wg_server_pub TEXT
);
INSERT INTO state (id, seq, seq_at) VALUES (1, 'initial', 0);

-- One-time invitation codes for pairing new devices.
-- Only the SHA-256 hash of the code is stored; deleted upon redemption.
CREATE TABLE invites (
  hash TEXT PRIMARY KEY,
  name TEXT NOT NULL DEFAULT 'device',
  is_admin INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

-- Permanent device tokens issued when an invitation is redeemed.
-- Only the SHA-256 hash of the token is stored.
CREATE TABLE devices (
  hash TEXT PRIMARY KEY,
  name TEXT NOT NULL DEFAULT 'device',
  is_admin INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

-- One-time codes for pairing a WireGuard/SSH client.
CREATE TABLE pairing_codes (
  hash TEXT PRIMARY KEY,
  created_at INTEGER NOT NULL
);

-- WireGuard peers and SSH public keys pending or synced with the PC server.
CREATE TABLE peers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  wg_pub TEXT NOT NULL UNIQUE,
  ssh_pub TEXT NOT NULL,
  wg_ip TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL,
  synced INTEGER NOT NULL DEFAULT 0
);

-- Audit log table (admin read-only via GET /logs).
CREATE TABLE logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event TEXT NOT NULL,
  device_id TEXT,
  device_name TEXT,
  detail TEXT,
  created_at INTEGER NOT NULL
);

CREATE INDEX idx_logs_created_at ON logs (created_at DESC);
