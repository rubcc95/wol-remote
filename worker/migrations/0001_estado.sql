-- Una sola fila. Las fechas son milisegundos Unix.
CREATE TABLE estado (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  seq TEXT NOT NULL,
  seq_at INTEGER NOT NULL,
  visto_at INTEGER
);
INSERT INTO estado (id, seq, seq_at) VALUES (1, 'inicial', 0);
