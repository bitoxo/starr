-- The welcome on Discover for new members: 1 from a member's creation until
-- they dismiss it. The default 0 means "no welcome": members who exist at
-- this update never see it, and neither does a member created by an older
-- release running on this schema, which does not know the column.
ALTER TABLE member ADD COLUMN welcome_pending INTEGER NOT NULL DEFAULT 0
    CHECK (welcome_pending IN (0, 1));
