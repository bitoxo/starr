-- Invitations that carry artists to follow ("starter follows"): a JSON
-- array of `{"mbid": "…", "name": "…"}` (name only where the admin picked
-- the artist by search); accepting follows them for the new member. NULL
-- for invitations without and for rows an older binary inserts. Additive
-- (ADR 0008): an older release ignores the column.
ALTER TABLE invitation ADD COLUMN preset_artists TEXT
    CHECK (preset_artists IS NULL OR (json_valid(preset_artists) AND json_type(preset_artists) = 'array'));
