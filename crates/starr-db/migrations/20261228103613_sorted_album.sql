-- What the sorter put into the music folder for an order (JSON): `edition` (a
-- release ID at MusicBrainz), `tracks`, how many it has, and `missing`, those
-- without a file (`count`, and the `first` names). An album has as many tracks
-- as this edition, not as the usual one.
--
-- It outlives the delivery and the request, as the files do. NULL when no
-- sorter said so, also for everything sorted before.
ALTER TABLE acquisition_sorting ADD COLUMN album TEXT;
