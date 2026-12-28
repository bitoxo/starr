-- play_time_ms: how long the tracks of an album last together, as the server
-- says. files_since: when Starr first saw the files it shows now, by that and
-- their number. A server can show old files long after others took their place,
-- and last_seen only says when Starr asked. NULL: not known.
ALTER TABLE inventory ADD COLUMN play_time_ms INTEGER;
ALTER TABLE inventory ADD COLUMN files_since TEXT;
