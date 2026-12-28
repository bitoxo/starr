-- loaded: the service said that it loads files for the album, so what lies
-- in the folder of the order is its work. One that only got the order may
-- never have written a thing. For the time before, nobody knows.
ALTER TABLE acquisition_had ADD COLUMN loaded INTEGER NOT NULL DEFAULT 0 CHECK (loaded IN (0, 1));
