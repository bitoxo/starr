-- When a member said they asked Spotify for their streaming history. It
-- takes Spotify days to send the file; until then Starr shows on every
-- device what is awaited and since when. The row goes when the member
-- confirms an import from Spotify, says they no longer wait, or deletes
-- their plays, and with the member. Additive (ADR 0008): an older release
-- ignores it; what its tombstones leave behind is cleaned up by the next
-- newer release's housekeeping.
CREATE TABLE spotify_request (
    member_id    INTEGER PRIMARY KEY NOT NULL REFERENCES member (id) ON DELETE CASCADE,
    requested_at TEXT NOT NULL
) STRICT;
