-- When `inventory.sync` last stored what it read from this media server;
-- NULL until then, and for services nothing is read from.
--
-- Additive: an older release leaves the column as it is.
ALTER TABLE service_instance ADD COLUMN library_read_at TEXT;
