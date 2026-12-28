-- Since when, and by whom, the artists a source watches are dealt with: an
-- admin has followed those that matter and leaves the others on purpose.
-- NULL while nobody has said so. Goes with the row: another address may be
-- another service, with other artists.
ALTER TABLE source_watched_artists ADD COLUMN settled_at TEXT;
ALTER TABLE source_watched_artists ADD COLUMN settled_by TEXT;
