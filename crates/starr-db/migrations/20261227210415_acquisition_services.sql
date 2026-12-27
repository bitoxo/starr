-- Several services an admin runs, instead of one key.
--
-- acquisition_service: a service with its own key (only the SHA-256 hash is
-- kept), its role (`adapter` gets albums and brings files; `sorter`, one at
-- most, tags what was delivered) and its place in the admin's order.
-- version, state (`ready`, `attention`) and state_text are what it says
-- about itself, NULL until it does. Ids are never given out twice.
--
-- The one key there was becomes the first service. acquisition_key goes: no
-- release ever had it, so none reads it, and a hash left behind would look
-- like a key that still works.
CREATE TABLE acquisition_service (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    name           TEXT NOT NULL UNIQUE COLLATE NOCASE,
    role           TEXT NOT NULL,
    position       INTEGER NOT NULL,
    key_hash       BLOB NOT NULL UNIQUE,
    created_at     TEXT NOT NULL,
    key_created_at TEXT NOT NULL,
    last_used_at   TEXT,
    paused_at      TEXT,
    version        TEXT,
    state          TEXT,
    state_text     TEXT
) STRICT;

CREATE UNIQUE INDEX acquisition_service_one_sorter ON acquisition_service (role)
    WHERE role = 'sorter';

INSERT INTO acquisition_service
    (name, role, position, key_hash, created_at, key_created_at, last_used_at)
SELECT 'Service 1', 'adapter', 1, key_hash, created_at, created_at, last_used_at
FROM acquisition_key;

DROP TABLE acquisition_key;

-- acquisition_offer: now who has an album, and what they said last. An album
-- that goes to another service gets a new row, so `seq` is a position in the
-- list of every service.
--
-- service_id: who has it; NULL while it rests, or when that service was
-- removed after it delivered.
-- offered_at: since when.
-- delivered_by: the adapter whose files these are, once delivered.
-- code: why, as a short word (sorter only).
-- rest_until: all adapters passed it on; it starts again with the first
-- then. `status` says how it ended (`not_found`, `unavailable`).
ALTER TABLE acquisition_offer ADD COLUMN service_id INTEGER
    REFERENCES acquisition_service (id) ON DELETE SET NULL;
ALTER TABLE acquisition_offer ADD COLUMN offered_at TEXT;
ALTER TABLE acquisition_offer ADD COLUMN delivered_by INTEGER
    REFERENCES acquisition_service (id) ON DELETE SET NULL;
ALTER TABLE acquisition_offer ADD COLUMN code TEXT;
ALTER TABLE acquisition_offer ADD COLUMN rest_until TEXT;

CREATE INDEX acquisition_offer_service ON acquisition_offer (service_id);
CREATE INDEX acquisition_offer_delivered_by ON acquisition_offer (delivered_by);

-- acquisition_pass: the adapters that passed an album on since it started
-- with the first one, and how (`not_found`, `unavailable`, `partial`,
-- `returned`, `silent`).
CREATE TABLE acquisition_pass (
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    service_id     INTEGER NOT NULL REFERENCES acquisition_service (id) ON DELETE CASCADE,
    how            TEXT NOT NULL,
    message        TEXT,
    at             TEXT NOT NULL,
    PRIMARY KEY (acquisition_id, service_id)
) STRICT;

CREATE INDEX acquisition_pass_service ON acquisition_pass (service_id);

-- acquisition_again: the last delivery of this adapter was not what was
-- wanted, and why (`wrong_album`, `incomplete`). It is told so when it has
-- the album again.
CREATE TABLE acquisition_again (
    acquisition_id INTEGER PRIMARY KEY REFERENCES acquisition (id) ON DELETE CASCADE,
    service_id     INTEGER NOT NULL REFERENCES acquisition_service (id) ON DELETE CASCADE,
    reason         TEXT NOT NULL,
    message        TEXT,
    at             TEXT NOT NULL
) STRICT;

CREATE INDEX acquisition_again_service ON acquisition_again (service_id);

-- What the one service had, it keeps; what it did not find counts as passed
-- on. Without a service nobody has anything.
INSERT INTO acquisition_pass (acquisition_id, service_id, how, message, at)
SELECT o.acquisition_id, s.id, 'not_found', o.message, o.reported_at
FROM acquisition_offer o, acquisition_service s
WHERE o.status = 'not_found';

DELETE FROM acquisition_offer
WHERE status = 'not_found' OR NOT EXISTS (SELECT 1 FROM acquisition_service);

UPDATE acquisition_offer SET
    service_id = (SELECT id FROM acquisition_service),
    offered_at = coalesce(reported_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    delivered_by = iif(status = 'delivered', (SELECT id FROM acquisition_service), NULL);
