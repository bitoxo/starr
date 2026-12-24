-- What members say about artists in their mixes, and what it does to the
-- mixes they have. Additive: an older release ignores the statements and
-- takes an edition made because of one for any other.

CREATE TABLE mix_statement (
    id          INTEGER PRIMARY KEY,
    member_id   INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    -- not_artist: in none of their mixes. phase: what they played of the
    -- artist up to `stated_at` does not count. No CHECK, so a further one is
    -- no rebuild.
    kind        TEXT NOT NULL,
    -- `starr_mix::ArtistKey`: what an artist is told apart by, not an ID of
    -- a server.
    artist      TEXT NOT NULL CHECK (json_valid(artist)),
    -- As the member's mix had it.
    artist_name TEXT NOT NULL,
    stated_at   TEXT NOT NULL,
    UNIQUE (member_id, kind, artist)
) STRICT;

-- The edition this one took the place of before its time, because of a
-- statement. Taken back, that one is still there.
ALTER TABLE mix_edition ADD COLUMN replaces INTEGER REFERENCES mix_edition (id) ON DELETE SET NULL;
-- It is `replaces` without some of its tracks, not another mix.
ALTER TABLE mix_edition ADD COLUMN shortened INTEGER NOT NULL DEFAULT 0 CHECK (shortened IN (0, 1));

-- The edition the member had when a statement left nothing of the mix:
-- `edition_id` is NULL then. Taken back, that one is still there.
ALTER TABLE mix_target ADD COLUMN withdrawn_edition_id
    INTEGER REFERENCES mix_edition (id) ON DELETE SET NULL;

CREATE INDEX mix_edition_replaces ON mix_edition (replaces) WHERE replaces IS NOT NULL;
