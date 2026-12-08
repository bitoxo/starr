-- Audiobookshelf as the podcast source: the library and folder new podcasts
-- are created in, picked per category from the instance's own `podcast`
-- libraries. Expand only (rollback-safe); every column is nullable and an older
-- binary ignores it.
--
-- * `service_role.source_library_id`, `service_role.source_folder_id`: the
--   category's choice (Audiobookshelf IDs, UUID text). Not inside `settings`:
--   releases read that JSON with `deny_unknown_fields` and would fail the
--   whole category list (same rule as `metadata_profile_id`).
-- * `kept_source_settings.source_library_id`, `.source_folder_id`: kept with
--   the other source settings when the source role goes, restored when the
--   same instance becomes the source again.
-- * `source_lists.libraries`: the libraries with their folders as last read
--   by `sources.lists` (JSON, NULL for sources without them and for lists an
--   older binary stored).

ALTER TABLE service_role ADD COLUMN source_library_id TEXT
    CHECK (source_library_id IS NULL OR kind = 'source');

ALTER TABLE service_role ADD COLUMN source_folder_id TEXT
    CHECK (source_folder_id IS NULL OR kind = 'source');

ALTER TABLE kept_source_settings ADD COLUMN source_library_id TEXT;

ALTER TABLE kept_source_settings ADD COLUMN source_folder_id TEXT;

ALTER TABLE source_lists ADD COLUMN libraries TEXT
    CHECK (libraries IS NULL OR json_valid(libraries));
