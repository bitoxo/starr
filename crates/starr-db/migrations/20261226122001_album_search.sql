-- Searching again for albums the source did not find.
--
-- acquisition.last_searched_at: when acquisitions.sync last had the source
-- search the album again (not the search at its submission); NULL before
-- the first one.
-- acquisition.search_count: how often it did, since the submission.
-- acquisition.source_unmonitored: the source did not monitor the album or
-- its artist at the last sync: it is not searched again meanwhile.
--
-- acquisition.search_failures, search_failed_at: how often in a row the
-- source did not take the command to search it again, and when last; after
-- a second time Starr waits longer and longer. 0 and NULL once it did.
--
-- Expand only: nullable columns and some with defaults, which an older
-- release ignores.
ALTER TABLE acquisition ADD COLUMN last_searched_at TEXT;
ALTER TABLE acquisition ADD COLUMN search_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE acquisition ADD COLUMN source_unmonitored INTEGER NOT NULL DEFAULT 0
    CHECK (source_unmonitored IN (0, 1));
ALTER TABLE acquisition ADD COLUMN search_failures INTEGER NOT NULL DEFAULT 0;
ALTER TABLE acquisition ADD COLUMN search_failed_at TEXT;
