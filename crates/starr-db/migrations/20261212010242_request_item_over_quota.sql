-- Why an item waits for an admin when the member's request quota was the
-- reason: request mode `auto` would have approved it, but `quota_used`
-- units were already counted in the window of `quota_limit` per
-- `quota_days` days when it was requested. Admins see it as "over quota
-- (5 of 5 in 7 days)". All three set or all NULL (no marker: within the
-- quota, unlimited, request mode `approval`, attached, or an admin had to
-- decide again anyway). Kept as it was when requested; later quota changes
-- do not rewrite it.
--
-- Expand only (rollback-safe): the columns are nullable and an older
-- binary ignores them; items it creates have no marker.

ALTER TABLE request_item ADD COLUMN quota_used INTEGER
    CHECK (quota_used IS NULL OR quota_used >= 0);

ALTER TABLE request_item ADD COLUMN quota_limit INTEGER
    CHECK ((quota_limit IS NULL) = (quota_used IS NULL)
           AND (quota_limit IS NULL OR quota_limit BETWEEN 1 AND 999));

ALTER TABLE request_item ADD COLUMN quota_days INTEGER
    CHECK ((quota_days IS NULL) = (quota_used IS NULL)
           AND (quota_days IS NULL OR quota_days BETWEEN 1 AND 365));
