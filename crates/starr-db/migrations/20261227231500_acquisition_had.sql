-- acquisition_had: the services that ever had an album, so that only those
-- learn from a late report what became of it.
CREATE TABLE acquisition_had (
    acquisition_id INTEGER NOT NULL REFERENCES acquisition (id) ON DELETE CASCADE,
    service_id     INTEGER NOT NULL REFERENCES acquisition_service (id) ON DELETE CASCADE,
    PRIMARY KEY (acquisition_id, service_id)
) STRICT;

CREATE INDEX acquisition_had_service ON acquisition_had (service_id);

INSERT INTO acquisition_had (acquisition_id, service_id)
SELECT acquisition_id, service_id FROM acquisition_offer WHERE service_id IS NOT NULL
UNION SELECT acquisition_id, delivered_by FROM acquisition_offer WHERE delivered_by IS NOT NULL
UNION SELECT acquisition_id, service_id FROM acquisition_pass;

-- part_since: since when Starr sees that the files in place are only a part
-- of the album.
ALTER TABLE acquisition_offer ADD COLUMN part_since TEXT;
