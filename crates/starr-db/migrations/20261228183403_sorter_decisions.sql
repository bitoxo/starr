-- sorter_delivery: what was delivered for an album, as it came, one row per
-- delivery the sorter said something about. delivery is the number in
-- acquisition_sorting; negative after another order for the same album was
-- merged into this one. service_id and service (its name then) are who
-- brought it: both NULL for files the admin put there. delivered (JSON) is
-- what the sorter read: names, tags, lengths and a checksum of the audio
-- before anything was tagged.
CREATE TABLE sorter_delivery (
    id             INTEGER PRIMARY KEY,
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    delivery       INTEGER NOT NULL,
    service_id     INTEGER REFERENCES acquisition_service (id) ON DELETE SET NULL,
    service        TEXT,
    brought_at     TEXT NOT NULL,
    delivered      TEXT NOT NULL,
    at             TEXT NOT NULL
) STRICT;

CREATE INDEX sorter_delivery_acquisition ON sorter_delivery (acquisition_id, delivery);
CREATE INDEX sorter_delivery_service ON sorter_delivery (service_id);

-- sorter_decision: what the sorter decided about a delivery without asking,
-- and which edition an admin chose (kind admin_chose), one row per decision.
-- detail (JSON) is what it rests on, in numbers and names. Neither table is
-- cleared when the delivery or the request ends.
CREATE TABLE sorter_decision (
    id             INTEGER PRIMARY KEY,
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    delivery       INTEGER NOT NULL,
    kind           TEXT NOT NULL,
    detail         TEXT NOT NULL,
    at             TEXT NOT NULL
) STRICT;

CREATE INDEX sorter_decision_acquisition ON sorter_decision (acquisition_id, delivery);

-- When all services had their turn and brought only what could not be used,
-- the sorter gets the best of it once more, to ask the admin about it.
-- revived is the number that delivery had, as long as the files are with the
-- sorter; revived_until the last delivery that was in question for it: older
-- ones are not asked about again.
ALTER TABLE acquisition_sorting ADD COLUMN revived INTEGER;
ALTER TABLE acquisition_sorting ADD COLUMN revived_until INTEGER;
