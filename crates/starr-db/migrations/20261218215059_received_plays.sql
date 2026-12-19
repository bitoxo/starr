-- Music plays a member lets Starr receive from their music server, stored
-- for that member alone. Nothing here is filled until a member turns
-- receiving on. Additive (ADR 0008): an older release ignores all of it; a
-- member it deletes for good takes their plays along through the foreign
-- keys, and one it turns into a tombstone is cleaned up by the next newer
-- release's housekeeping.

-- A song exactly as a player described it, shared by all plays of all
-- members that were described the same way.
--
-- What identifies a song: everything the player said about it, missing
-- values included (see `song_identity`). MusicBrainz IDs are often missing
-- or wrong in file tags, so none of them can be the key alone, and artist
-- and title alone would merge a studio and a live take. It also matters
-- that rows are shared between members: if an ID alone named the row, the
-- first member to send it would choose the title everybody else sees for
-- it. With the whole description as identity a row never changes after it
-- was written, and nobody can alter another member's history.
--
-- The price: one recording heard from two albums, or before and after its
-- file was tagged, is two songs here. Recognising those as the same
-- recording is the job of matching songs to the library, which runs once
-- per song and can be repeated; merging here could not be undone.
CREATE TABLE song (
    id                  INTEGER PRIMARY KEY,
    artist              TEXT NOT NULL,
    title               TEXT NOT NULL,
    album               TEXT,
    track_number        INTEGER,
    duration_ms         INTEGER,
    -- MusicBrainz IDs, lower case with hyphens; NULL when not sent.
    recording_mbid      TEXT,
    release_mbid        TEXT,
    release_group_mbid  TEXT,
    -- The single artists behind `artist`, as JSON arrays in the order sent:
    -- names, and their MusicBrainz IDs. An entry that was empty or unusable
    -- is null and keeps its place. So when both arrays are there and equally
    -- long, the n-th name and the n-th ID are the same artist; otherwise
    -- (one is missing, or the player sent lists of different length) they
    -- cannot be paired. NULL when nothing usable was sent or it was too much.
    artist_names        TEXT CHECK (artist_names IS NULL OR json_valid(artist_names)),
    artist_mbids        TEXT CHECK (artist_mbids IS NULL OR json_valid(artist_mbids))
) STRICT;

-- NULLs are distinct in a unique index, so missing values are compared as
-- '' or 0, which are never stored. Looking a song up compares the same
-- expressions, so it is one search however many songs share a title.
CREATE UNIQUE INDEX song_identity ON song (
    artist, title, coalesce(album, ''), coalesce(track_number, 0), coalesce(duration_ms, 0),
    coalesce(recording_mbid, ''), coalesce(release_mbid, ''), coalesce(release_group_mbid, ''),
    coalesce(artist_names, ''), coalesce(artist_mbids, '')
);

-- One play. A member can have 300,000, so the row is narrow and the table
-- is its own index (WITHOUT ROWID). `played_at` is Unix time in seconds
-- (UTC) instead of text: that is what players send, in a third of the space.
CREATE TABLE play (
    member_id INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    played_at INTEGER NOT NULL,
    song_id   INTEGER NOT NULL REFERENCES song (id) ON DELETE RESTRICT,
    -- How long it was heard; NULL when the source does not say.
    ms_heard  INTEGER CHECK (ms_heard >= 0),
    -- Where the play came from: 1 = sent live by the music server. Further
    -- sources get further numbers (no CHECK, so adding one is no rebuild).
    source    INTEGER NOT NULL,
    PRIMARY KEY (member_id, played_at, song_id)
) STRICT, WITHOUT ROWID;

-- For the foreign key and for finding songs nobody's play uses any more.
CREATE INDEX play_song ON play (song_id);

-- How many plays the member has, kept along with them: the cap on a history
-- is checked on every play, and counting a million rows each time would hold
-- the write lock for that long.
ALTER TABLE member ADD COLUMN play_count INTEGER NOT NULL DEFAULT 0;

-- The token a member's music server sends plays with: at most one per
-- member, only its SHA-256 hash. Turning receiving off deletes the row.
CREATE TABLE play_token (
    member_id    INTEGER PRIMARY KEY NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    token_hash   BLOB NOT NULL,
    created_at   TEXT NOT NULL,
    last_used_at TEXT
) STRICT;

CREATE UNIQUE INDEX play_token_hash ON play_token (token_hash);
