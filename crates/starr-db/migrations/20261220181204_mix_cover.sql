-- The covers Starr gives the playlists it keeps. Additive: an older release
-- ignores it and leaves the covers as they are.

-- Which picture Starr last set, and on which playlist: a fingerprint of
-- both. NULL: none so far.
ALTER TABLE mix_target ADD COLUMN cover TEXT;
-- Failed attempts in a row; each one puts the next off for longer.
ALTER TABLE mix_target ADD COLUMN cover_failures INTEGER NOT NULL DEFAULT 0;
-- No attempt before then: the last one failed, or the server is too old to
-- take covers.
ALTER TABLE mix_target ADD COLUMN cover_after TEXT;
