-- Two new categories, `podcasts` and `audiobooks`, switched off.
--
-- They start with consume roles only: no catalog, no source, no requests,
-- so only the tables that can hold them now are widened: `category` (the
-- rows), `service_role` and `kept_source_settings` (both reference
-- `category`) and `entitlement`. The request, acquisition and follow
-- CHECKs widen together with the catalog when a category gets requests.
--
-- Expand only: columns, ids and data stay as they are, so an older
-- release reads the rebuilt tables unchanged and skips rows of categories
-- it does not know.
--
-- The category list is a CHECK, which SQLite cannot alter: the tables are
-- rebuilt. Foreign keys stay on inside the migration's transaction and
-- dropping a table deletes its rows first, so every table is copied
-- before anything is dropped: the new tables reference each other, the
-- old ones are dropped child first, and the renames carry the references
-- over to the final names. Nothing else in the schema points at them.

CREATE TABLE category_new (
    name         TEXT PRIMARY KEY CHECK (name IN ('movies', 'series', 'music', 'adult',
                     'podcasts', 'audiobooks')),
    enabled      INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    updated_at   TEXT NOT NULL,
    statement_at TEXT,
    statement_by TEXT CHECK (statement_by IS NULL OR statement_by <> '')
) STRICT;

INSERT INTO category_new (name, enabled, updated_at, statement_at, statement_by)
    SELECT name, enabled, updated_at, statement_at, statement_by FROM category;

INSERT INTO category_new (name, enabled, updated_at) VALUES
    ('podcasts', 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    ('audiobooks', 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

CREATE TABLE service_role_new (
    id                  INTEGER PRIMARY KEY,
    category            TEXT NOT NULL REFERENCES category_new (name),
    kind                TEXT NOT NULL CHECK (kind IN ('catalog', 'source', 'consume')),
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    is_default          INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    settings            TEXT CHECK (settings IS NULL OR json_valid(settings)),
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    metadata_profile_id INTEGER CHECK (metadata_profile_id IS NULL OR kind = 'source'),
    follow_cap_per_week INTEGER
        CHECK (follow_cap_per_week IS NULL OR follow_cap_per_week BETWEEN 1 AND 100),
    UNIQUE (category, kind, service_instance_id),
    CHECK (is_default = 0 OR kind = 'catalog')
) STRICT;

INSERT INTO service_role_new (id, category, kind, service_instance_id, is_default, settings,
        created_at, updated_at, metadata_profile_id, follow_cap_per_week)
    SELECT id, category, kind, service_instance_id, is_default, settings, created_at,
        updated_at, metadata_profile_id, follow_cap_per_week
    FROM service_role;

CREATE TABLE kept_source_settings_new (
    category            TEXT NOT NULL REFERENCES category_new (name),
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    settings            TEXT CHECK (settings IS NULL OR json_valid(settings)),
    metadata_profile_id INTEGER,
    PRIMARY KEY (category, service_instance_id)
) STRICT;

INSERT INTO kept_source_settings_new (category, service_instance_id, settings,
        metadata_profile_id)
    SELECT category, service_instance_id, settings, metadata_profile_id
    FROM kept_source_settings;

CREATE TABLE entitlement_new (
    id                  INTEGER PRIMARY KEY,
    member_id           INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    category            TEXT NOT NULL CHECK (category IN ('movies', 'series', 'music', 'adult',
                            'podcasts', 'audiobooks')),
    -- NULL = the whole category. Prepared for per-instance entitlements.
    service_instance_id INTEGER,
    enabled             INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    request_mode        TEXT NOT NULL DEFAULT 'approval'
                            CHECK (request_mode IN ('auto', 'approval')),
    updated_at          TEXT NOT NULL
) STRICT;

INSERT INTO entitlement_new (id, member_id, category, service_instance_id, enabled,
        request_mode, updated_at)
    SELECT id, member_id, category, service_instance_id, enabled, request_mode, updated_at
    FROM entitlement;

DROP TABLE kept_source_settings;
DROP TABLE service_role;
DROP TABLE category;
DROP TABLE entitlement;

ALTER TABLE category_new RENAME TO category;
ALTER TABLE service_role_new RENAME TO service_role;
ALTER TABLE kept_source_settings_new RENAME TO kept_source_settings;
ALTER TABLE entitlement_new RENAME TO entitlement;

CREATE UNIQUE INDEX service_role_one_source ON service_role (category) WHERE kind = 'source';
CREATE UNIQUE INDEX service_role_one_default_catalog
    ON service_role (category) WHERE kind = 'catalog' AND is_default = 1;
CREATE INDEX service_role_service_instance ON service_role (service_instance_id);

CREATE INDEX kept_source_settings_instance ON kept_source_settings (service_instance_id);

CREATE UNIQUE INDEX entitlement_member_category
    ON entitlement (member_id, category, ifnull(service_instance_id, 0));
