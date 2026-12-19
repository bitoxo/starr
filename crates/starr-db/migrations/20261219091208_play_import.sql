-- A member's import of past music plays: what they uploaded, what the check
-- found, and how far the background job is. At most one per member; the next
-- upload replaces it. Additive (ADR 0008): an older release ignores it.
--
-- Times of plays are Unix seconds as in `play`, others are text.
CREATE TABLE play_import (
    -- AUTOINCREMENT: an id names one upload for good, so a confirmation
    -- meant for a replaced upload never confirms the next one.
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id        INTEGER NOT NULL UNIQUE REFERENCES member (id) ON DELETE CASCADE,
    -- Where the plays come from, as `play.source` (2 = Spotify's extended
    -- streaming history). No CHECK, so a further source is no rebuild.
    source           INTEGER NOT NULL,
    -- Name of the upload in the data directory, made by Starr; NULL once it
    -- is deleted.
    file             TEXT,
    -- checked (waits for the member), waiting (for the job), running, done,
    -- failed.
    state            TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    finished_at      TEXT,
    -- What the check found; left-out entries by reason.
    plays            INTEGER NOT NULL,
    short_plays      INTEGER NOT NULL,
    first_played_at  INTEGER,
    last_played_at   INTEGER,
    private_session  INTEGER NOT NULL,
    not_music        INTEGER NOT NULL,
    incomplete       INTEGER NOT NULL,
    not_heard        INTEGER NOT NULL,
    -- How often the job started on it.
    attempts         INTEGER NOT NULL DEFAULT 0,
    -- Plays looked at since the job last started on it.
    processed        INTEGER NOT NULL DEFAULT 0,
    -- Plays this import added, over all its attempts.
    added            INTEGER NOT NULL DEFAULT 0,
    -- Plays without room in a full history, since the job last started.
    not_stored       INTEGER NOT NULL DEFAULT 0
) STRICT;
