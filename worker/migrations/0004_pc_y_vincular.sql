-- Latido del PC en modo servidor y clave pública WireGuard del servidor.
ALTER TABLE estado ADD COLUMN pc_visto_at INTEGER;
ALTER TABLE estado ADD COLUMN wg_server_pub TEXT;

-- Códigos de un solo uso para vincular un cliente SSH/WireGuard.
CREATE TABLE vincular_codigos (
  hash TEXT PRIMARY KEY,
  creada_at INTEGER NOT NULL
);

-- Peers WireGuard + claves SSH pendientes o ya sincronizados con el PC servidor.
CREATE TABLE peers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  nombre TEXT NOT NULL,
  wg_pub TEXT NOT NULL UNIQUE,
  ssh_pub TEXT NOT NULL,
  ip_wg TEXT NOT NULL UNIQUE,
  creado_at INTEGER NOT NULL,
  sincronizado INTEGER NOT NULL DEFAULT 0
);
