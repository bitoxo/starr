-- The artists a source looks for new albums of by itself (Lidarr), as last
-- read by the `sources.lists` job when an admin asked for them: an admin who
-- gives up the source follows them in Starr instead. Read in the worker, which
-- alone opens the source's key, and shown by the API; hence kept here.
--
-- `artists`: JSON list of `{"name", "mbid"}` (`mbid` null when the source has
-- none). `error` holds the code of a failed read; the list of the last
-- successful read stays. A new address drops the row, like `source_lists`.
-- A table of its own: an older release ignores it.
CREATE TABLE source_watched_artists (
    service_instance_id INTEGER PRIMARY KEY REFERENCES service_instance (id) ON DELETE CASCADE,
    artists             TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(artists)),
    fetched_at          TEXT,
    error               TEXT,
    attempted_at        TEXT NOT NULL
) STRICT;
