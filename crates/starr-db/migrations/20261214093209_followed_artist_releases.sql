-- Recent releases of followed artists, for Discover's "New from your
-- artists" lane, which reads only the database while the page loads.
--
-- artist_release: the release groups of an artist (catalog_item of kind
-- `artist`) first released on or after a recent window start, as the
-- worker last read them from MusicBrainz (`follows.check` and
-- `follows.record`, which read the artist's discography anyway). Each
-- read replaces the artist's rows. Only MusicBrainz data (CC0) is kept
-- here, never anything of Deezer. `album` holds the album facts the card
-- needs: artist credit, primary and secondary types. Additive (ADR 0008):
-- an older release ignores the table.

CREATE TABLE artist_release (
    artist_id     INTEGER NOT NULL REFERENCES catalog_item (id) ON DELETE CASCADE,
    -- The release group MBID.
    release_group TEXT NOT NULL CHECK (length(release_group) = 36),
    title         TEXT NOT NULL,
    -- First release date, `YYYY-MM-DD`.
    release_date  TEXT NOT NULL CHECK (release_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    poster_path   TEXT,
    album         TEXT NOT NULL CHECK (json_valid(album)),
    read_at       TEXT NOT NULL,
    PRIMARY KEY (artist_id, release_group)
) STRICT;

CREATE INDEX artist_release_date ON artist_release (release_date);
