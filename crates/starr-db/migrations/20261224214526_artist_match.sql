-- Which MusicBrainz artist a name in a member's plays stands for, so that
-- they can follow the artists they play most. Part of their history: deleted
-- with the plays and with the member. Additive (ADR 0008): an older release
-- ignores both tables; the next newer release deletes the rows of members
-- without plays. If an older one deletes a member's plays and new ones come
-- in before the update, the rows stay until the plays are deleted again.
CREATE TABLE artist_match (
    member_id  INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    -- The name as names are compared (lower case, plain quotes and hyphens).
    artist     TEXT NOT NULL,
    -- NULL: none of the artists on offer if the member said so, else not
    -- known.
    mbid        TEXT,
    -- 1: the member said so; 0: a search found only this one, or nobody
    -- certain.
    by_member   INTEGER NOT NULL CHECK (by_member IN (0, 1)),
    -- Last search for this member; NULL if there was none.
    searched_at TEXT,
    PRIMARY KEY (member_id, artist)
) STRICT, WITHOUT ROWID;

-- Members who asked for their artists to be matched, while names are left to
-- search for.
CREATE TABLE artist_match_request (
    -- Never used again: tells a request from one made after a deletion.
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id    INTEGER NOT NULL UNIQUE REFERENCES member (id) ON DELETE CASCADE,
    requested_at TEXT NOT NULL,
    -- Not before this time: later than now while MusicBrainz is down.
    run_after    TEXT NOT NULL
) STRICT;
