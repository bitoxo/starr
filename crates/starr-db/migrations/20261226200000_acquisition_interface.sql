-- The interface through which a service the admin runs reads the wishlist
-- and reports how far it is.
--
-- acquisition_key: its key, at most one; only the SHA-256 hash is kept.
-- Revoking deletes the row.
--
-- acquisition_offer: the albums of the wishlist the service was told about
-- or reported on. `seq` is the position a poller continues from; it only
-- grows (AUTOINCREMENT: also after rows were deleted). An album that leaves
-- the wishlist, or whose last report is a day old, loses its row and gets a
-- later one if it is (still) wanted.
--
-- status, progress, message, reported_at: the last report, NULL before the
-- first. A hint for the display and nothing else: no state of an acquisition
-- or a request follows from it. `status` has no CHECK, so that a later
-- release may know more of them.
--
-- Additive: an older release ignores both tables.
CREATE TABLE acquisition_key (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    key_hash     BLOB NOT NULL,
    created_at   TEXT NOT NULL,
    last_used_at TEXT
) STRICT;

CREATE TABLE acquisition_offer (
    seq            INTEGER PRIMARY KEY AUTOINCREMENT,
    acquisition_id INTEGER NOT NULL UNIQUE REFERENCES acquisition (id) ON DELETE CASCADE,
    status         TEXT,
    progress       REAL CHECK (progress BETWEEN 0 AND 1),
    message        TEXT,
    reported_at    TEXT,
    CHECK ((status IS NULL) = (reported_at IS NULL))
) STRICT;

CREATE INDEX acquisition_offer_reported ON acquisition_offer (reported_at)
    WHERE reported_at IS NOT NULL;
