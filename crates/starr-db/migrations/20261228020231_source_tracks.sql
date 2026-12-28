-- How many tracks an album has whose source has all of its files, as last
-- read there; NULL while it does not (or is no album). Such an album has
-- nothing left to load: it can move to the wishlist although no music
-- server shows it under its ID, and is not loaded a second time there.
--
-- NULL for every order from before; the next sync fills it in.
ALTER TABLE acquisition ADD COLUMN source_tracks INTEGER;
