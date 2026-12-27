-- Albums on a music server that carry no MusicBrainz ID and may be, or are,
-- albums Starr ordered without a source that says when they arrive.
--
-- state (no CHECK, so that a later one needs no rebuild):
--   suggested: an admin decides; only shown while the order is open.
--   confirmed: it is the order. The album also has its row in album_match,
--     which is what keeps it available; at most one per order.
--   refused: not this album, or taken back. Never offered for this order
--     again, and Starr confirms nothing else for it without asking.
--
-- artist, title, year, tracks: as the server said last. `remote_id` is its
-- own ID, which can change when files are retagged or moved.
--
-- service_instance_id: NULL once the server was removed. A match is then gone
-- like one the server lists no longer, and a refusal still says that Starr
-- does not decide alone.
--
-- decided_by: the admin's username, kept as text; NULL when Starr did.
--
-- missing_runs: complete readings in a row without the album; vanished_at:
-- since when it counts as gone, and an admin is asked.
--
-- Additive: an older release ignores the table and sees an album marked as
-- arrived.
CREATE TABLE server_album_match (
    id                  INTEGER PRIMARY KEY,
    catalog_item_id     INTEGER NOT NULL REFERENCES catalog_item (id) ON DELETE CASCADE,
    service_instance_id INTEGER REFERENCES service_instance (id) ON DELETE SET NULL,
    remote_id           TEXT NOT NULL,
    state               TEXT NOT NULL,
    artist              TEXT,
    title               TEXT NOT NULL,
    year                INTEGER,
    tracks              INTEGER,
    found_at            TEXT NOT NULL,
    last_seen           TEXT NOT NULL,
    missing_runs        INTEGER NOT NULL DEFAULT 0 CHECK (missing_runs >= 0),
    vanished_at         TEXT,
    decided_at          TEXT,
    decided_by          TEXT,
    UNIQUE (catalog_item_id, service_instance_id, remote_id)
) STRICT;

CREATE UNIQUE INDEX server_album_match_confirmed ON server_album_match (catalog_item_id)
    WHERE state = 'confirmed';
-- An album on a server is one order at most.
CREATE UNIQUE INDEX server_album_match_listed
    ON server_album_match (service_instance_id, remote_id) WHERE state = 'confirmed';
CREATE INDEX server_album_match_service ON server_album_match (service_instance_id, remote_id);
