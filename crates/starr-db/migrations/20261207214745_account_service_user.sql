-- Starr's own account in a consume service: the remote ID of the user the
-- instance's API key acts as (Audiobookshelf keys belong to a user), stored
-- by each successful account scan; NULL where the service names none
-- (Jellyfin and Emby keys belong to no user) or before the first scan.
-- The account is privileged in the service, so it is never offered for
-- adoption; the admin pages mark it as Starr's.
--
-- Expand only: one nullable column. An older binary neither reads nor
-- writes it.
ALTER TABLE service_instance ADD COLUMN accounts_service_user TEXT;
