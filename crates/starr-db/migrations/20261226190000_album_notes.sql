-- Albums a member misses that MusicBrainz does not have (yet). A note orders
-- nothing: Starr looks for the album regularly, and once it is there the
-- note becomes an ordinary request of everyone who misses it.
--
-- `state`, `found_by` and `release_type` have no CHECK: a later release may
-- know more of them without rebuilding a table. `state` is `open`, `found`
-- (`release_group` says which album), `closed` (by an admin), `withdrawn`
-- (nobody misses it any more) or `merged` (into `merged_into`).
CREATE TABLE album_entry (
    id INTEGER PRIMARY KEY,
    -- The artist's MBID and name, both from MusicBrainz.
    mb_artist TEXT NOT NULL,
    artist_name TEXT NOT NULL,
    -- Only what a member or an admin typed. All of it is NULL for a note
    -- made from a Deezer page: that keeps the ID, and everything else is
    -- read live.
    title TEXT,
    release_type TEXT,
    -- `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    released TEXT,
    track_count INTEGER,
    barcode TEXT,
    deezer_id INTEGER,
    state TEXT NOT NULL DEFAULT 'open',
    release_group TEXT,
    -- `deezer`, `barcode` or `admin`.
    found_by TEXT,
    found_at TEXT,
    merged_into INTEGER REFERENCES album_entry (id) ON DELETE SET NULL,
    -- Why an admin closed it, for those who miss it.
    closed_reason TEXT,
    -- Open: when to look for it again. Found: when to try again for those
    -- who could not get their request yet.
    next_check_at TEXT NOT NULL,
    -- Requests made before an admin reopened it no longer answer it.
    reopened_at TEXT,
    created_at TEXT NOT NULL,
    -- The last time anything but `next_check_at` changed.
    updated_at TEXT NOT NULL,
    CHECK (title IS NOT NULL OR deezer_id IS NOT NULL)
) STRICT;

CREATE INDEX album_entry_due ON album_entry (state, next_check_at);
CREATE INDEX album_entry_artist ON album_entry (mb_artist, state);
CREATE INDEX album_entry_merged_into ON album_entry (merged_into) WHERE merged_into IS NOT NULL;

-- Who misses it. `state` (no CHECK, as above): `waiting`, `requested`
-- (`request_id` says with which request), `available` (it was there already)
-- or `closed` (with the note, by an admin).
CREATE TABLE album_entry_member (
    entry_id INTEGER NOT NULL REFERENCES album_entry (id) ON DELETE CASCADE,
    member_id INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    state TEXT NOT NULL DEFAULT 'waiting',
    -- The album is found, but the member's quota is used up.
    over_quota INTEGER NOT NULL DEFAULT 0 CHECK (over_quota IN (0, 1)),
    request_id INTEGER REFERENCES request (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (entry_id, member_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX album_entry_member_member ON album_entry_member (member_id, state);
CREATE INDEX album_entry_member_request ON album_entry_member (request_id)
    WHERE request_id IS NOT NULL;

-- Albums of MusicBrainz that may be a noted one, for an admin to decide.
-- Title, artist, type and date are MusicBrainz's. A refused one stays, so it
-- is not suggested again.
CREATE TABLE album_entry_candidate (
    entry_id INTEGER NOT NULL REFERENCES album_entry (id) ON DELETE CASCADE,
    release_group TEXT NOT NULL,
    -- `deezer`, `barcode` or `title`.
    found_by TEXT NOT NULL,
    title TEXT NOT NULL,
    artist_name TEXT NOT NULL,
    release_type TEXT,
    released TEXT,
    refused_at TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (entry_id, release_group)
) STRICT, WITHOUT ROWID;
