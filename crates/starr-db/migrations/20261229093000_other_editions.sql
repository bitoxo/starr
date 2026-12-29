-- An admin can say that an album is another edition than the sorter took it
-- for. Of sorter_correction, kind gets one more: edition (the files get the
-- names and tags of that release ID; plan is the sorter's own word for all
-- that happens then). SQLite cannot change a CHECK, so the table is made
-- anew; nothing refers to it.
CREATE TABLE sorter_correction_new (
    id             TEXT PRIMARY KEY,
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    kind           TEXT NOT NULL
                   CHECK (kind IN ('wrong', 'poor', 'put_back', 'take', 'edition')),
    delivery       INTEGER,
    run            TEXT,
    edition        TEXT,
    plan           TEXT,
    by_name        TEXT NOT NULL,
    at             TEXT NOT NULL,
    state          TEXT NOT NULL CHECK (state IN ('open', 'done', 'refused', 'ended')),
    code           TEXT,
    returned       INTEGER,
    kept           TEXT,
    moved_at       TEXT
) STRICT;

INSERT INTO sorter_correction_new
    (id, acquisition_id, kind, delivery, run, by_name, at, state, code, returned, kept, moved_at)
SELECT id, acquisition_id, kind, delivery, run, by_name, at, state, code, returned, kept, moved_at
FROM sorter_correction ORDER BY rowid;

DROP TABLE sorter_correction;
ALTER TABLE sorter_correction_new RENAME TO sorter_correction;

CREATE INDEX sorter_correction_acquisition ON sorter_correction (acquisition_id, at);
CREATE UNIQUE INDEX sorter_correction_open
    ON sorter_correction (acquisition_id, (kind = 'poor')) WHERE state = 'open';
CREATE INDEX sorter_correction_moved ON sorter_correction (moved_at) WHERE moved_at IS NOT NULL;

-- look: the sorter is asked what editions the files can be (an ID; NULL once
-- it answered). looked (JSON): its last answer, for one state of the folder.
-- same_since: the last row of sorter_delivery when the files became another
-- edition. Those up to it are what is in the folder and, with other tags, in
-- the bin too.
ALTER TABLE acquisition_sorting ADD COLUMN look TEXT;
ALTER TABLE acquisition_sorting ADD COLUMN looked TEXT;
ALTER TABLE acquisition_sorting ADD COLUMN same_since INTEGER;
