-- A changed base URL or credential is checked before it is applied.
--
-- An admin's new URL and/or credential waits here as the candidate while
-- the current values keep serving everything else. `services.check` with
-- the candidate flag checks it: on success the worker moves it into
-- `base_url` / `credential_*` (one transaction) and clears these columns;
-- on failure the current values stay and `pending_error` holds the error
-- code until the admin edits or discards the candidate. The pending
-- credential is sealed exactly like the current one.
--
-- `pending_at` marks that a candidate exists (since when); the other
-- columns are NULL for what the candidate leaves unchanged.
--
-- Expand only: nullable columns an older binary ignores.

ALTER TABLE service_instance ADD COLUMN pending_at TEXT;
ALTER TABLE service_instance ADD COLUMN pending_base_url TEXT
    CHECK (pending_base_url IS NULL OR pending_at IS NOT NULL);
ALTER TABLE service_instance ADD COLUMN pending_credential_sealed BLOB
    CHECK (pending_credential_sealed IS NULL OR pending_at IS NOT NULL);
ALTER TABLE service_instance ADD COLUMN pending_credential_recipient TEXT
    CHECK ((pending_credential_recipient IS NULL) = (pending_credential_sealed IS NULL));
ALTER TABLE service_instance ADD COLUMN pending_credential_class TEXT
    CHECK (pending_credential_class IS NULL OR pending_credential_class IN ('service', 'catalog'))
    CHECK ((pending_credential_class IS NULL) = (pending_credential_sealed IS NULL));
ALTER TABLE service_instance ADD COLUMN pending_error TEXT
    CHECK (pending_error IS NULL OR pending_at IS NOT NULL);
