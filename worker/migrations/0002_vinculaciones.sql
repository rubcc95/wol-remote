-- Códigos de un solo uso para vincular dispositivos nuevos.
-- Solo se guarda el hash SHA-256 del código; se borra al canjearse.
CREATE TABLE invitaciones (
  hash TEXT PRIMARY KEY,
  creada_at INTEGER NOT NULL
);

-- Claves permanentes emitidas al canjear una invitación.
-- Solo se guarda el hash SHA-256 de la clave.
CREATE TABLE dispositivos (
  hash TEXT PRIMARY KEY,
  creado_at INTEGER NOT NULL
);
