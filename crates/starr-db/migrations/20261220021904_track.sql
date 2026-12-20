-- The music tracks the household's music servers hold, and which of them a
-- heard song is. Additive (ADR 0008): an older release ignores it, and what
-- it deletes (a service, a song nobody's play uses any more) takes the rows
-- here along through the foreign keys.

-- One track on one music server: household data, nobody's listening.
--
-- The row's own id is what other tables refer to. `remote_id` is only a
-- cache: servers give out new IDs. Then the row is found again by its file,
-- or by its names if it was moved as well, and keeps its id.
CREATE TABLE track (
    id                  INTEGER PRIMARY KEY,
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    remote_id           TEXT NOT NULL,
    -- The server's library it lies in, and its path there.
    library_id          TEXT NOT NULL,
    path                TEXT NOT NULL,
    -- Described like `song`.
    artist              TEXT NOT NULL,
    title               TEXT NOT NULL,
    album               TEXT,
    track_number        INTEGER,
    duration_ms         INTEGER,
    recording_mbid      TEXT,
    release_mbid        TEXT,
    release_group_mbid  TEXT,
    artist_names        TEXT CHECK (artist_names IS NULL OR json_valid(artist_names)),
    disc_number         INTEGER,
    album_artist        TEXT,
    year                INTEGER,
    -- A JSON array of names; NULL without one.
    genres              TEXT CHECK (genres IS NULL OR json_valid(genres)),
    compilation         INTEGER NOT NULL CHECK (compilation IN (0, 1)),
    -- Complete listings in a row without the track, and the time of the
    -- first of them; 0 and NULL while it is listed.
    missing_runs        INTEGER NOT NULL DEFAULT 0,
    missing_since       TEXT,
    -- When that was enough to call it gone. The row stays, in case it
    -- returns.
    gone_since          TEXT
) STRICT;

CREATE UNIQUE INDEX track_remote ON track (service_instance_id, remote_id);

-- How far `tracks.sync` is with a service.
CREATE TABLE track_listing (
    service_instance_id INTEGER PRIMARY KEY NOT NULL
        REFERENCES service_instance (id) ON DELETE CASCADE,
    -- When the server's tracks were last read to the end; NULL before.
    listed_at           TEXT,
    -- The version of the matching rules every song was last matched with
    -- against the tracks as they are now; 0 once a track changed.
    matched_rules       INTEGER NOT NULL DEFAULT 0
) STRICT;

-- The track a song is on a server. A song without a row was not looked at
-- yet. Nothing here names a member, and the row goes with its song.
CREATE TABLE song_track (
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    song_id             INTEGER NOT NULL REFERENCES song (id) ON DELETE CASCADE,
    -- NULL: the server does not have it.
    track_id            INTEGER REFERENCES track (id) ON DELETE CASCADE,
    -- How it was recognised: 1 recording ID, 2 release ID and track number,
    -- 3 release group ID and title, 4 artist and title (uncertain). No
    -- CHECK on the numbers, so a further one is no rebuild.
    method              INTEGER,
    PRIMARY KEY (service_instance_id, song_id),
    CHECK ((track_id IS NULL) = (method IS NULL))
) STRICT, WITHOUT ROWID;

-- For the foreign keys; the second also finds the songs of a track.
CREATE INDEX song_track_song ON song_track (song_id);
CREATE INDEX song_track_track ON song_track (track_id);
