-- Albums an admin says the music server has although Starr does not
-- recognise them there: files without MusicBrainz tags, or an edition with
-- fewer tracks than MusicBrainz counts.
--
-- One row per album (its own catalog item, not its release group). While it
-- is there and the album's place on the wishlist is `available`, no check of
-- the music server takes the album away again; an admin takes the row back.
--
-- marked_by: the admin's username, kept as text like in the audit log.
--
-- Additive: an older release ignores the table and sees an available album.
CREATE TABLE album_match (
    id              INTEGER PRIMARY KEY,
    catalog_item_id INTEGER NOT NULL REFERENCES catalog_item (id) ON DELETE CASCADE,
    marked_at       TEXT NOT NULL,
    marked_by       TEXT NOT NULL
) STRICT;

CREATE UNIQUE INDEX album_match_item ON album_match (catalog_item_id);
