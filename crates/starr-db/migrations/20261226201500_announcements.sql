-- Announcements: what admins tell members.
--
-- announcement: what was written, for whom, and whether it was taken back.
-- The notifications of its recipients name it (payload `announcementId`)
-- and hold no text of their own. `audience` is JSON: `{"kind":"everybody"}`,
-- `{"kind":"categories","categories":[…]}` or
-- `{"kind":"members","members":[…]}`. `send_key` belongs to one press of the
-- send button: a second one sends nothing.
--
-- announcement_dismissal: who closed the strip about it.
--
-- announcement_email_off: who switched announcements by email off. They are
-- the one kind that comes by email unless a member says no, so their choice
-- is a row of its own and not one of member_notification_pref, which lists
-- what somebody switched on.
--
-- `announcement` joins the member kinds; the notification tables are rebuilt
-- as in 20261225145511 (CHECK constraints cannot be altered).
--
-- Expand only: an older binary knows none of the new tables,
-- leaves the new kind out of lists and deliveries, and cannot touch who
-- switched it off.

CREATE TABLE announcement (
    id            INTEGER PRIMARY KEY,
    send_key      TEXT NOT NULL UNIQUE,
    title         TEXT NOT NULL,
    text          TEXT NOT NULL,
    link          TEXT,
    audience      TEXT NOT NULL CHECK (json_valid(audience)),
    by_email      INTEGER NOT NULL CHECK (by_email IN (0, 1)),
    -- The strip is shown until then; none: until the member closes it.
    ends_at       TEXT,
    -- How many members got it, and how many of them by email as well.
    recipients    INTEGER NOT NULL,
    emails        INTEGER NOT NULL,
    -- Names as text: they survive a removed admin.
    sent_by       TEXT NOT NULL,
    sent_at       TEXT NOT NULL,
    taken_back_by TEXT,
    taken_back_at TEXT,
    CHECK ((taken_back_by IS NULL) = (taken_back_at IS NULL))
) STRICT;

CREATE INDEX announcement_sent ON announcement (sent_at);

CREATE TABLE announcement_dismissal (
    announcement_id INTEGER NOT NULL REFERENCES announcement (id) ON DELETE CASCADE,
    member_id       INTEGER NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    PRIMARY KEY (announcement_id, member_id)
) STRICT;

CREATE INDEX announcement_dismissal_member ON announcement_dismissal (member_id);

CREATE TABLE announcement_email_off (
    member_id INTEGER PRIMARY KEY REFERENCES member (id) ON DELETE CASCADE
) STRICT;

CREATE TABLE notification_new (
    id         INTEGER PRIMARY KEY,
    member_id  INTEGER REFERENCES member (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('request_approved', 'request_rejected',
                   'request_revoked', 'request_partially_available', 'request_available',
                   'request_failed', 'follow_requested', 'follow_capped', 'account_activate',
                   'spotify_reminder', 'announcement', 'approval_pending',
                   'acquisition_failed', 'import_blocked', 'account_privileged', 'account_locked',
                   'service_failing', 'service_recovered')),
    payload    TEXT NOT NULL CHECK (json_valid(payload)),
    dedup_key  TEXT NOT NULL,
    created_at TEXT NOT NULL,
    read_at    TEXT,
    -- Member kinds go to a member, admin kinds to the admin stream.
    CHECK ((member_id IS NULL)
           = (kind IN ('approval_pending', 'acquisition_failed', 'import_blocked',
                       'account_privileged', 'account_locked', 'service_failing',
                       'service_recovered')))
) STRICT;

INSERT INTO notification_new (id, member_id, kind, payload, dedup_key, created_at, read_at)
    SELECT id, member_id, kind, payload, dedup_key, created_at, read_at FROM notification;

CREATE TABLE notification_delivery_new (
    id              INTEGER PRIMARY KEY,
    notification_id INTEGER NOT NULL REFERENCES notification_new (id) ON DELETE CASCADE,
    channel_id      INTEGER NOT NULL REFERENCES notification_channel (id) ON DELETE CASCADE,
    state           TEXT NOT NULL CHECK (state IN ('pending', 'delivered', 'failed')),
    attempts        INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at TEXT,
    error_code      TEXT,
    last_error      TEXT,
    delivered_at    TEXT,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    UNIQUE (notification_id, channel_id),
    CHECK (state <> 'failed' OR last_error IS NOT NULL)
) STRICT;

INSERT INTO notification_delivery_new (id, notification_id, channel_id, state, attempts,
        next_attempt_at, error_code, last_error, delivered_at, created_at, updated_at)
    SELECT id, notification_id, channel_id, state, attempts, next_attempt_at, error_code,
        last_error, delivered_at, created_at, updated_at
    FROM notification_delivery;

DROP TABLE notification_delivery;
DROP TABLE notification;

ALTER TABLE notification_new RENAME TO notification;
ALTER TABLE notification_delivery_new RENAME TO notification_delivery;

CREATE INDEX notification_stream ON notification (member_id, id);
CREATE UNIQUE INDEX notification_member_dedup ON notification (member_id, dedup_key);
CREATE INDEX notification_unread ON notification (member_id) WHERE read_at IS NULL;
CREATE INDEX notification_created ON notification (created_at);

CREATE INDEX notification_delivery_due ON notification_delivery (state, next_attempt_at);
CREATE INDEX notification_delivery_channel ON notification_delivery (channel_id);
