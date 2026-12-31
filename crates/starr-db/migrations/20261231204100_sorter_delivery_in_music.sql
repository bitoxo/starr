-- The schedule asks every few seconds whether files were put into the music
-- folder since the last scan, and the table keeps every delivery.
CREATE INDEX sorter_delivery_in_music ON sorter_delivery (at) WHERE place = 'music';
