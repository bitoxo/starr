-- The scans Starr asks a music server for once files are in place, one row
-- for each server it asked or an admin decided about.
--
-- off: an admin wants none from Starr. wanted_at: since when an admin waits
-- for one ("Check now").
-- asked_at: when Starr last asked. under_way: the end of that one was not seen
-- yet; seen: but that it ran. look_at: nothing more is done before that.
-- settled_at: files in place before this had their scan. covered_at: and it is
-- certain that it ended and Starr read everything after that. The two differ
-- where a server doesn't tell. judged_at: the covered_at the albums were last
-- compared by.
-- epoch: goes up when the connection or the libraries change, so that a run
-- that began before stores nothing about them.
-- error: why the last one could not be asked for, or how it went wrong.
--
-- Additive: an older release ignores the table, and starts no scans.
CREATE TABLE library_scan (
    service_instance_id INTEGER PRIMARY KEY REFERENCES service_instance (id) ON DELETE CASCADE,
    off                 INTEGER NOT NULL DEFAULT 0 CHECK (off IN (0, 1)),
    wanted_at           TEXT,
    asked_at            TEXT,
    under_way           INTEGER NOT NULL DEFAULT 0 CHECK (under_way IN (0, 1)),
    seen                INTEGER NOT NULL DEFAULT 0 CHECK (seen IN (0, 1)),
    look_at             TEXT,
    settled_at          TEXT,
    covered_at          TEXT,
    judged_at           TEXT,
    epoch               INTEGER NOT NULL DEFAULT 0,
    error               TEXT
) STRICT;
