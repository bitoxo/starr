-- wrong_since: when an admin last said that the files of the album are another
-- one. What a music server shows of it does not count then. replaced_at: when
-- other files were in place after that; from the first time the server was
-- read later, it counts again.
ALTER TABLE acquisition_sorting ADD COLUMN wrong_since TEXT;
ALTER TABLE acquisition_sorting ADD COLUMN replaced_at TEXT;
-- Few albums are, and every look at the library asks.
CREATE INDEX acquisition_sorting_wrong ON acquisition_sorting (acquisition_id)
    WHERE wrong_since IS NOT NULL;
-- brought_at: when the service last delivered files for the album; wrong_at:
-- when those were last another album. The turns end once the album is there;
-- these still tell who gets it again if it is wrong, or that the next one
-- does.
ALTER TABLE acquisition_had ADD COLUMN brought_at TEXT;
ALTER TABLE acquisition_had ADD COLUMN wrong_at TEXT;
