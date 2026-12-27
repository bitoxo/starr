-- Since when a service the admin runs says that the files of an album are
-- in place.
--
-- Kept apart from its last report (acquisition_offer), which is dropped
-- after a day without news: the album is then offered again, but it still
-- was delivered and not recognised, and admins are told so. The row goes
-- when the service begins anew with the album, and with the album's place
-- on the wishlist. One from before the album was last put on the list
-- (acquisition.submitted_at) says nothing any more.
--
-- Additive: an older release ignores the table. What it leaves behind is
-- old by the same rules.
CREATE TABLE acquisition_delivery (
    acquisition_id INTEGER PRIMARY KEY REFERENCES acquisition (id) ON DELETE CASCADE,
    delivered_at   TEXT NOT NULL
) STRICT;
