-- Editions of mixes a member wants to keep: Starr writes each one once, as a
-- playlist of its own, and never touches it again. Additive: an older release
-- ignores the table; what waits in it is written by the next newer one.
--
-- A row has all the writing needs, so that it is the edition the member saw,
-- whatever becomes of the mix. Nothing is ever deleted on a server because of
-- a row, or because one goes.
CREATE TABLE kept_mix (
    id                  INTEGER PRIMARY KEY,
    member_id           INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    family              TEXT NOT NULL,
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    -- The server's ID of the account.
    owner_id            TEXT NOT NULL,
    -- `mix_edition.built_at`: with the mix, what tells the edition. Not its
    -- row, which goes and whose number may be given out again. An edition
    -- that lost tracks to "Not this artist" is still the same one.
    built_at            TEXT NOT NULL,

    -- The playlist's name, in the member's language at that time.
    name                TEXT NOT NULL,
    language            TEXT NOT NULL,
    -- For the cover, as in `mix_edition`.
    seed                INTEGER NOT NULL,
    about               TEXT NOT NULL CHECK (json_valid(about)),
    -- `track.id`s, in order; none once the playlist is there.
    tracks              TEXT NOT NULL CHECK (json_valid(tracks)),

    -- waiting (to be made), kept (it is there, and Starr is done with it),
    -- failed (until the member asks again).
    state               TEXT NOT NULL DEFAULT 'waiting',
    -- Playlists of that name the account had before Starr made this one;
    -- noted before the first request. NULL: Starr did not begin yet.
    namesakes           TEXT CHECK (namesakes IS NULL OR json_valid(namesakes)),
    playlist_id         TEXT,
    -- Failed attempts in a row that were not the server being away.
    failures            INTEGER NOT NULL DEFAULT 0,
    -- Error code of the last attempt; NULL if it went well.
    trouble             TEXT,
    -- When to go on; NULL: nothing to do.
    check_after         TEXT,
    -- A run is at it until then, at the latest.
    busy_until          TEXT,
    UNIQUE (member_id, family, service_instance_id, owner_id, built_at)
) STRICT;

CREATE INDEX kept_mix_due ON kept_mix (check_after) WHERE check_after IS NOT NULL;
CREATE INDEX kept_mix_service ON kept_mix (service_instance_id, owner_id);
