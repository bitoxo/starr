-- Deezer mapping.
--
-- Which MusicBrainz entity a Deezer album or artist is: a Deezer album ID
-- maps to a release-group MBID, a Deezer artist ID to an artist MBID.
-- `mbid` NULL means "MusicBrainz does not know it (yet)": tried again once
-- `retry_after` has passed. `method` says how the mapping was found (or,
-- for "not found", the last way tried): a URL relation in MusicBrainz, the
-- album's barcode, or the single artist credited on a mapped album.
--
-- Only Deezer IDs and MusicBrainz-derived data: never any Deezer metadata
-- (titles, names, barcodes, dates or images).
--
-- Additive only: older releases do not read this table.

CREATE TABLE deezer_mapping (
    kind        TEXT NOT NULL CHECK (kind IN ('album', 'artist')),
    deezer_id   INTEGER NOT NULL CHECK (deezer_id > 0),
    -- Release group (album) or artist MBID, lower-case hyphenated.
    mbid        TEXT CHECK (mbid IS NULL OR (length(mbid) = 36 AND mbid GLOB
                    '[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]-[0-9a-f][0-9a-f][0-9a-f][0-9a-f]-[0-9a-f][0-9a-f][0-9a-f][0-9a-f]-[0-9a-f][0-9a-f][0-9a-f][0-9a-f]-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]')),
    method      TEXT NOT NULL CHECK (method IN ('url', 'barcode', 'credit')),
    checked_at  TEXT NOT NULL,
    -- Set exactly when nothing was found.
    retry_after TEXT,
    CHECK ((mbid IS NULL) = (retry_after IS NOT NULL)),
    PRIMARY KEY (kind, deezer_id)
) STRICT;

-- The reverse read: the Deezer IDs of an MBID.
CREATE INDEX deezer_mapping_mbid ON deezer_mapping (kind, mbid);
