-- Importing the past plays a music server recorded for a member's account
-- there (`play_import.source` and `play.source` 3). Such an import has no
-- upload and no confirmation: entering the account's password starts it.
-- Additive (ADR 0008): an older release ignores all of it.

-- The server the plays come from; NULL for an upload, and once the service
-- is removed from Starr.
ALTER TABLE play_import ADD COLUMN service_instance_id INTEGER
    REFERENCES service_instance (id) ON DELETE SET NULL;

-- Why it failed, where the member can do something about it.
ALTER TABLE play_import ADD COLUMN failure TEXT;

-- Plays whose song the server no longer names to the account, since the job
-- last started.
ALTER TABLE play_import ADD COLUMN unreadable INTEGER NOT NULL DEFAULT 0;

CREATE INDEX play_import_service ON play_import (service_instance_id);

-- User name and password of that account on their way to the worker, sealed
-- for it alone and bound to member and service (as `password_handoff`,
-- ADR 0010). Deleted as soon as the login was made or refused, with the
-- import whatever ends it, and useless after one hour (`expires_at`).
CREATE TABLE play_import_login (
    import_id  INTEGER PRIMARY KEY REFERENCES play_import (id) ON DELETE CASCADE,
    recipient  TEXT NOT NULL CHECK (recipient <> ''),
    sealed     BLOB NOT NULL,
    expires_at TEXT NOT NULL
) STRICT;

CREATE INDEX play_import_login_expiry ON play_import_login (expires_at);
