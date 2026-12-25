-- Since when a service's checks have failed without a success in between.
-- Set together with the first failure, which alone does not count yet
-- (`last_error` stays as it was); cleared by the next successful check.
ALTER TABLE service_instance ADD COLUMN failing_since TEXT;

UPDATE service_instance SET failing_since = last_check_at WHERE last_error IS NOT NULL;
