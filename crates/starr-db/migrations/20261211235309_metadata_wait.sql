-- Albums Lidarr's metadata does not know yet.
--
-- acquisition.metadata_wait_since: the first failure of the current
-- submission because the source's metadata did not know the album yet.
-- While set and pending, requests.submit tries again once a day; 30 days
-- after it the acquisition fails like any other. Cleared when the
-- acquisition is submitted or started over.
--
-- Expand only: a nullable column an older release ignores.
ALTER TABLE acquisition ADD COLUMN metadata_wait_since TEXT;
