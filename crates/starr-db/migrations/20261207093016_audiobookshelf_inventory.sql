-- Audiobookshelf inventory: podcasts and audiobooks of the libraries the
-- podcasts and audiobooks categories watch in. Podcasts are keyed by their
-- iTunes ID (`podcast:itunes:<id>`), else their normalised feed URL
-- (`podcast:feed:<sha256 of the normalised URL>`, never the URL); audiobooks by ASIN
-- (`audiobook:asin:<ASIN>`), else ISBN-13 (`audiobook:isbn:<digits>`).
-- Items without one are counted as unmatched, never stored.
--
-- `inventory.kind` widens to `podcast` and `audiobook`. The kind list is a
-- CHECK, which SQLite cannot alter, so the table is rebuilt: same columns,
-- same rows, same indexes, plus a key-prefix CHECK per new kind. No unit
-- count is stored for them yet (`tracks` stays albums only); the episode
-- count comes with the podcast source when availability needs it.
--
-- Rollback: nothing references `inventory` (no foreign key
-- reaches into it), its rows are a cache that `inventory.sync` rebuilds,
-- and an older binary names its columns in every read and write and reads
-- `kind` as text, so podcast and audiobook rows neither trip it nor count
-- for its categories (they carry no TMDB, TVDB, IMDb or release-group
-- key). It reports an Audiobookshelf instance in its `inventory.sync` as
-- failed (adapter unknown) without touching its rows, so that job stays
-- "expectation unmet" while an Audiobookshelf watches in a category.

CREATE TABLE inventory_new (
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    natural_key         TEXT NOT NULL,
    kind                TEXT NOT NULL
        CHECK (kind IN ('movie', 'series', 'album', 'podcast', 'audiobook')),
    tmdb_id             INTEGER,
    tvdb_id             INTEGER,
    imdb_id             TEXT,
    remote_id           TEXT NOT NULL,
    server_id           TEXT,
    title               TEXT NOT NULL,
    year                INTEGER,
    seasons             TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(seasons)),
    present_since       TEXT,
    last_seen           TEXT NOT NULL,
    missing_runs        INTEGER NOT NULL DEFAULT 0 CHECK (missing_runs >= 0),
    gone_since          TEXT,
    library_ids         TEXT
        CHECK (library_ids IS NULL OR (json_valid(library_ids) AND json_type(library_ids) = 'array')),
    tracks              INTEGER CHECK (tracks IS NULL OR (tracks >= 0 AND kind = 'album')),
    PRIMARY KEY (service_instance_id, natural_key),
    CHECK ((present_since IS NULL) <> (gone_since IS NULL)),
    -- Albums are keyed by their release group only.
    CHECK ((kind = 'album') = (natural_key GLOB 'album:mbrg:*')),
    CHECK ((kind = 'podcast') = (natural_key GLOB 'podcast:itunes:*'
        OR natural_key GLOB 'podcast:feed:*')),
    CHECK ((kind = 'audiobook') = (natural_key GLOB 'audiobook:asin:*'
        OR natural_key GLOB 'audiobook:isbn:*'))
) STRICT;

INSERT INTO inventory_new (service_instance_id, natural_key, kind, tmdb_id, tvdb_id, imdb_id,
        remote_id, server_id, title, year, seasons, present_since, last_seen, missing_runs,
        gone_since, library_ids, tracks)
    SELECT service_instance_id, natural_key, kind, tmdb_id, tvdb_id, imdb_id, remote_id,
        server_id, title, year, seasons, present_since, last_seen, missing_runs, gone_since,
        library_ids, tracks
    FROM inventory;

DROP TABLE inventory;
ALTER TABLE inventory_new RENAME TO inventory;

CREATE INDEX inventory_tmdb_id ON inventory (tmdb_id) WHERE tmdb_id IS NOT NULL;
CREATE INDEX inventory_tvdb_id ON inventory (tvdb_id) WHERE tvdb_id IS NOT NULL;
CREATE INDEX inventory_imdb_id ON inventory (imdb_id) WHERE imdb_id IS NOT NULL;
-- Albums are found by their key across instances.
CREATE INDEX inventory_album_key ON inventory (natural_key) WHERE kind = 'album';
