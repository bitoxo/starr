-- Request quotas: at most `quota_limit` new units per member and category in
-- a rolling window of `quota_days` days. Over the quota a request waits for
-- an admin instead of being approved by request mode `auto`; nobody is
-- blocked. Expand only (rollback-safe): every column is nullable or
-- defaulted and an older binary ignores it.
--
-- * `category.quota_limit`, `.quota_days`: the category's default for every
--   member. Both NULL = unlimited (the default, so an upgrade changes
--   nothing).
-- * `entitlement.quota_limit`, `.quota_days`, `.quota_unlimited`: the
--   member's own setting for the category:
--     - limit and days NULL, unlimited 0: inherit the category default;
--     - limit and days NULL, unlimited 1: unlimited, whatever the default;
--     - limit and days set, unlimited 0: this quota instead of the default.
-- * `request_item.attached`: the item was admitted by attaching to an
--   acquisition that was already approved or running. Such items cost
--   nothing extra and do not count against the quota. An older binary
--   writes 0 (counted); that only ever over-counts.
--
-- Backfill of `attached`, from what earlier releases recorded: a candidate
-- is an item approved when its request was created and linked to an
-- acquisition older than the request (attached, or a failed/cancelled one
-- started over: both keep the acquisition's `created_at`). The request's
-- creation event says how many of its items attached ("N attached to
-- running acquisitions"). Only when every candidate of a request is
-- accounted for that way are they marked; otherwise nothing in it is
-- (over-counting, never under-counting).
--
-- Rollback: an older release editing a member's entitlements rewrites the
-- rows without these columns, so that member's quota settings fall back
-- to inherit; it ignores quotas anyway.
--
-- Limits: 1..999 units per 1..365 days.

ALTER TABLE category ADD COLUMN quota_limit INTEGER
    CHECK (quota_limit IS NULL OR quota_limit BETWEEN 1 AND 999);

ALTER TABLE category ADD COLUMN quota_days INTEGER
    CHECK ((quota_days IS NULL) = (quota_limit IS NULL)
           AND (quota_days IS NULL OR quota_days BETWEEN 1 AND 365));

ALTER TABLE entitlement ADD COLUMN quota_limit INTEGER
    CHECK (quota_limit IS NULL OR quota_limit BETWEEN 1 AND 999);

ALTER TABLE entitlement ADD COLUMN quota_days INTEGER
    CHECK ((quota_days IS NULL) = (quota_limit IS NULL)
           AND (quota_days IS NULL OR quota_days BETWEEN 1 AND 365));

ALTER TABLE entitlement ADD COLUMN quota_unlimited INTEGER NOT NULL DEFAULT 0
    CHECK (quota_unlimited IN (0, 1) AND (quota_unlimited = 0 OR quota_limit IS NULL));

ALTER TABLE request_item ADD COLUMN attached INTEGER NOT NULL DEFAULT 0
    CHECK (attached IN (0, 1));

UPDATE request_item SET attached = 1
WHERE id IN (
    WITH candidate AS (
        SELECT i.id, i.request_id FROM request_item i
        JOIN request r ON r.id = i.request_id
        JOIN acquisition a ON a.id = i.acquisition_id
        WHERE i.decided_at = r.created_at AND a.created_at < r.created_at
    ),
    counted AS (
        SELECT request_id, count(*) AS n FROM candidate GROUP BY request_id
    )
    SELECT c.id FROM candidate c
    JOIN counted k ON k.request_id = c.request_id
    WHERE EXISTS (
        SELECT 1 FROM request_event e
        WHERE e.request_id = c.request_id AND e.from_state IS NULL
          AND (e.detail LIKE k.n || ' attached to running acquisitions%'
               OR e.detail LIKE '%; ' || k.n || ' attached to running acquisitions%')));
