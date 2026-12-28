-- Última IP pública vista en /seq (cabecera CF-Connecting-IP de la Raspberry).
ALTER TABLE estado ADD COLUMN ip TEXT;
ALTER TABLE estado ADD COLUMN ip_at INTEGER;
