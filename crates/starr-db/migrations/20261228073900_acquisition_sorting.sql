-- acquisition_sorting: what the sorter and the admin have to settle about the
-- files of an album, one row for every album a sorter ever had or an admin
-- started over.
--
-- delivery counts the deliveries and never starts again, so a report on an
-- older one is told from one on this one. findings (JSON) is what the sorter
-- asks, question the random ID of exactly these findings. decision is the
-- question the admin answered last; edition (a release ID at MusicBrainz)
-- and replace (the sorter's permit for the old files it named) are the
-- answers, basis the state of the files they are for.
--
-- refused_at: when an admin last did not want the files the album had. From
-- then on, those another source has of it are not in place either, until the
-- album is put on the list anew.
CREATE TABLE acquisition_sorting (
    acquisition_id INTEGER PRIMARY KEY REFERENCES acquisition (id) ON DELETE CASCADE,
    delivery       INTEGER NOT NULL,
    question       TEXT,
    findings       TEXT,
    decision       TEXT,
    basis          TEXT,
    edition        TEXT,
    replace        TEXT,
    decided_at     TEXT,
    refused_at     TEXT
) STRICT;

INSERT INTO acquisition_sorting (acquisition_id, delivery)
SELECT o.acquisition_id, 1 FROM acquisition_offer o
JOIN acquisition_service s ON s.id = o.service_id AND s.role = 'sorter';
