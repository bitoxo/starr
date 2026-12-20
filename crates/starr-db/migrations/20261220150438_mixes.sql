-- Mixes: playlists Starr builds for a member from their plays and keeps in
-- their account on a music server. Nothing is filled until a member turns
-- mixes on. Additive: an older release ignores all of it. What it
-- deletes (a member, a service) takes along what is theirs; a playlist of a
-- deleted member stays known in `mix_target` and is removed by the next newer
-- release.

-- A row: this member has mixes on.
CREATE TABLE mix_setting (
    member_id   INTEGER PRIMARY KEY NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    -- IANA name, from the member's browser.
    time_zone   TEXT NOT NULL,
    since       TEXT NOT NULL,
    -- When to look for mixes to build again.
    build_after TEXT NOT NULL
) STRICT;

CREATE INDEX mix_setting_due ON mix_setting (build_after);

-- A kind of mix the member chose or turned off. It stays when mixes are
-- turned off, so that turning them on again brings back the same ones.
CREATE TABLE mix (
    id        INTEGER PRIMARY KEY,
    member_id INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    -- on_repeat, back_then, your_day. No CHECK, so a further one is no
    -- rebuild.
    family    TEXT NOT NULL,
    enabled   INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    UNIQUE (member_id, family)
) STRICT;

-- A mix as it was built once, for one music server: tracks are those of a
-- server. Never changed afterwards.
CREATE TABLE mix_edition (
    id                  INTEGER PRIMARY KEY,
    mix_id              INTEGER NOT NULL REFERENCES mix (id) ON DELETE CASCADE,
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    built_at            TEXT NOT NULL,
    -- With both of them the same input gives the same mix again.
    seed                INTEGER NOT NULL,
    engine_version      INTEGER NOT NULL,
    -- `starr_mix::About`.
    about               TEXT NOT NULL CHECK (json_valid(about)),
    -- In order: `{"track": track.id, "reason": starr_mix::Reason}`.
    tracks              TEXT NOT NULL CHECK (json_valid(tracks))
) STRICT;

CREATE INDEX mix_edition_mix ON mix_edition (mix_id, service_instance_id);
CREATE INDEX mix_edition_service ON mix_edition (service_instance_id);

-- One mix in one account on a music server, and the playlist there.
--
-- This row is all that knows the playlist. So it outlives the member, their
-- mixes and their plays: without an edition to keep there, the playlist is
-- to be removed, and only then the row goes.
CREATE TABLE mix_target (
    id                  INTEGER PRIMARY KEY,
    member_id           INTEGER REFERENCES member (id) ON DELETE SET NULL,
    family              TEXT NOT NULL,
    service_instance_id INTEGER NOT NULL REFERENCES service_instance (id) ON DELETE CASCADE,
    -- The server's ID of the account.
    owner_id            TEXT NOT NULL,
    -- kept, let_go (the member changed the playlist), deleted (by the
    -- member). Starr never touches the playlist of the last two again.
    state               TEXT NOT NULL DEFAULT 'kept',

    -- What is to be there; NULL: no playlist.
    edition_id          INTEGER REFERENCES mix_edition (id) ON DELETE SET NULL,
    -- Why there is no edition: too little data, with the figures.
    shortage            TEXT CHECK (shortage IS NULL OR json_valid(shortage)),

    -- What is there, as far as Starr knows. Tracks are `track.id`s: the
    -- server may give out new IDs.
    playlist_id         TEXT,
    written_edition_id  INTEGER REFERENCES mix_edition (id) ON DELETE SET NULL,
    written_name        TEXT,
    written             TEXT CHECK (written IS NULL OR json_valid(written)),
    -- What is being written; noted before the first request. Left behind by
    -- an interruption, it tells Starr's own half-finished work from a
    -- member's change.
    pending_name        TEXT,
    pending             TEXT CHECK (pending IS NULL OR json_valid(pending)),
    -- Playlists of that name the account had before Starr made one.
    namesakes           TEXT CHECK (namesakes IS NULL OR json_valid(namesakes)),
    -- Since when the playlist differs in a way that may be the server's
    -- doing; a complete listing of its tracks later than this decides.
    differs_since       TEXT,

    -- Error code of the last attempt; NULL if it went well.
    trouble             TEXT,
    -- When to look at the playlist next; NULL: no need.
    check_after         TEXT,
    -- A run is at it until then, at the latest.
    busy_until          TEXT,
    -- An admin took the account away from the member: hands off.
    released_at         TEXT,
    UNIQUE (member_id, family, service_instance_id, owner_id)
) STRICT;

CREATE INDEX mix_target_due ON mix_target (check_after) WHERE check_after IS NOT NULL;
CREATE INDEX mix_target_service ON mix_target (service_instance_id, owner_id);
CREATE INDEX mix_target_edition ON mix_target (edition_id);
CREATE INDEX mix_target_written ON mix_target (written_edition_id);

-- When the listing began that last read the server's tracks to the end
-- without a gap: what it did not name was not there.
ALTER TABLE track_listing ADD COLUMN completed_at TEXT;
