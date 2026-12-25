-- How the tracks of the music servers sound. Additive (ADR 0008): an older
-- release ignores both; the tracks it lists meanwhile keep an outdated
-- `file` until the next listing of a newer one.

-- Something that is different once the file is, as the server says it: only
-- to be compared. NULL until the next listing.
ALTER TABLE track ADD COLUMN file TEXT;

-- What measuring a track came to: one row, gone with the track. A track that
-- keeps its row under a new ID of the server keeps this too.
--
-- The rest of the row is about one `file` and one `version` of the analyser.
-- When either is another one now, the track is measured again, and `analysis`
-- stays in use until that is done.
--
-- A sound vector will change with its model and not with this analyser, so
-- it belongs in a table of its own.
CREATE TABLE track_sound (
    track_id         INTEGER PRIMARY KEY NOT NULL REFERENCES track (id) ON DELETE CASCADE,
    -- The last result (`starr_audio::Analysis`) and the analyser it is from.
    analysis         TEXT CHECK (analysis IS NULL OR json_valid(analysis)),
    analysis_version INTEGER,
    file             TEXT,
    version          INTEGER NOT NULL,
    -- `measured`; `unreadable`: left alone; `waiting`: to be tried again.
    -- No CHECK, so a further one is no rebuild.
    state            TEXT NOT NULL,
    -- Failures that were the track's own.
    failures         INTEGER NOT NULL,
    -- Code of why it is not measured; names nothing.
    reason           TEXT,
    -- Seconds that were not enough before the window closed.
    stopped_after    INTEGER,
    tried_at         TEXT NOT NULL,
    CHECK ((analysis IS NULL) = (analysis_version IS NULL))
) STRICT;
