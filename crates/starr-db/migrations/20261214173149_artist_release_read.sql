-- When the worker last kept a followed artist's recent releases
-- (`artist_release`), also when it found none: an artist without rows
-- may simply have released nothing lately. Artists followed without a
-- row here are read promptly by `follows.record` (after an upgrade, the
-- follows that existed before `artist_release` did), and "New from your
-- artists" says it is still catching up while any of a member's are
-- unread. Additive (ADR 0008): an older release ignores the table.

CREATE TABLE artist_release_read (
    artist_id INTEGER PRIMARY KEY REFERENCES catalog_item (id) ON DELETE CASCADE,
    read_at   TEXT NOT NULL
) STRICT;
