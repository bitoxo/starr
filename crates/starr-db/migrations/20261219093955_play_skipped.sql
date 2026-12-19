-- Whether the listener skipped the song: 1, 0, or NULL when the source does
-- not say, as with plays sent live. Kept as the source says it, never derived
-- from how long the song was heard. Additive (ADR 0008).
ALTER TABLE play ADD COLUMN skipped INTEGER CHECK (skipped IN (0, 1));
