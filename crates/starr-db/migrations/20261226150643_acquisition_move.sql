-- Open albums an admin wants moved from a music source to the wishlist.
--
-- `requests.submit` works the rows off: it stops what Starr turned on at the
-- source and moves the album in the same transaction that deletes the row.
-- Until then the album stays where it is, so a process that dies in between
-- goes on with the row.
--
-- stopping_at: Starr began to stop the album at the source. Whatever came of
-- it, a move called off after that has to submit the album there again.
--
-- failed_at, error_code, last_error: the attempt ended and the album stayed
-- with its source, and why. Such a row is only read by admins; asking again
-- clears it.
--
-- requested_by: the admin's username, for the history of the requests.
--
-- Additive: an older release ignores the table and leaves the albums with
-- their source.
CREATE TABLE acquisition_move (
    acquisition_id INTEGER PRIMARY KEY REFERENCES acquisition (id) ON DELETE CASCADE,
    requested_at   TEXT NOT NULL,
    requested_by   TEXT NOT NULL,
    stopping_at    TEXT,
    failed_at      TEXT,
    error_code     TEXT,
    last_error     TEXT
) STRICT;
