-- sorter_correction: an admin's word that something decided about an album
-- was not right, one row each time. Never cleared: it is the history too.
-- kind: wrong (the files are another album), poor (better files are wanted),
-- put_back (what went to the bin last returns), take (delivery, which was
-- sent back, is taken as it is). run is the state of the folder the admin
-- meant; NULL: no file moves. open until the sorter did it, or refused with
-- code; ended: something else was said since. An album is looked for again
-- while poor is open. moved_at: when files in the music folder changed for
-- it. kept (JSON) names files that could not be moved.
CREATE TABLE sorter_correction (
    id             TEXT PRIMARY KEY,
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('wrong', 'poor', 'put_back', 'take')),
    delivery       INTEGER,
    run            TEXT,
    by_name        TEXT NOT NULL,
    at             TEXT NOT NULL,
    state          TEXT NOT NULL CHECK (state IN ('open', 'done', 'refused', 'ended')),
    code           TEXT,
    returned       INTEGER,
    kept           TEXT,
    moved_at       TEXT
) STRICT;

CREATE INDEX sorter_correction_acquisition ON sorter_correction (acquisition_id, at);
-- One at a time; that better files are wanted waits beside it.
CREATE UNIQUE INDEX sorter_correction_open
    ON sorter_correction (acquisition_id, (kind = 'poor')) WHERE state = 'open';
CREATE INDEX sorter_correction_moved ON sorter_correction (moved_at) WHERE moved_at IS NOT NULL;

-- run: the sorter's name for the state of the album's folder; bin (JSON):
-- what went to the bin for it last. kept_since: an admin said that these
-- files are right, so nothing replaces them without being asked.
ALTER TABLE acquisition_sorting ADD COLUMN run TEXT;
ALTER TABLE acquisition_sorting ADD COLUMN bin TEXT;
ALTER TABLE acquisition_sorting ADD COLUMN kept_since TEXT;

-- refused: files like these are not taken for this album again. By the
-- sorter's own rules (wrong_album, incomplete; for 30 days) or an admin
-- (wrong, poor, put_back). place: where the files are now, music or bin;
-- NULL when neither is known.
ALTER TABLE sorter_delivery ADD COLUMN refused TEXT;
ALTER TABLE sorter_delivery ADD COLUMN place TEXT;
