# Security

Starr holds API keys to your Radarr, Sonarr, Lidarr, Whisparr, Jellyfin, Emby, Navidrome and Audiobookshelf, and it is often reachable from the internet. Security reports are the most useful thing you can send.

## Reporting a vulnerability

Please report privately through GitHub: **[Report a vulnerability](https://github.com/bitoxo/starr/security/advisories/new)** (Security tab → Advisories). Do not open a public issue or discussion.

Include what you found, how to reproduce it, the Starr version (or commit) and your setup (single container or web/worker split, reverse proxy). A proof of concept helps but isn't required.

What to expect: Starr has one maintainer, so this is best effort. I aim to acknowledge a report within a week, agree on a fix and a disclosure date with you, and credit you in the advisory and the changelog unless you'd rather not be named.

Independent review of Starr's security design and code is welcome; this page is the overview. Ask about a specific part in Discussions or through an advisory.

## Supported versions

Only the latest release gets security fixes.

## Scope

In scope: the Starr server, worker and [sorter](https://bitoxo.github.io/starr/sorter/), the web UI, the container image, and the documented deployment examples. Examples of what matters most:

- reading or using a service API key, a member's password or a TOTP secret without authorisation
- bypassing login, two-factor, re-authentication, CSRF checks or the plan-only mode for media server accounts
- reading a member's music plays, or adding to them without that member's token
- titles, names or images from the private category reaching a notification channel or a log, or its existence reaching a member who isn't allowed to see it
- getting Starr to send requests to hosts it shouldn't (SSRF), or to write to a service in a way the admin didn't confirm
- a delivered file that makes the sorter run code, write or delete outside its folders, or damage music that is already there

Out of scope: vulnerabilities in Radarr, Sonarr, Jellyfin and the other services themselves (report them upstream), attacks that need an admin's session or shell access to the host, and missing hardening of your own reverse proxy.

## What Starr stores

Everything lives in `/config` (or the key files you point to with `STARR_SECRET_KEY_FILE` and `STARR_WEB_KEY_FILE`):

| What | How |
|---|---|
| Admin and member passwords | Argon2 hashes only |
| Session, invitation and set-password tokens, TOTP recovery codes, the token a member's music server sends plays with | SHA-256 hashes only |
| Service credentials (API keys, the Navidrome admin password), SMTP password, webhook and Discord URLs | Encrypted with `secret.key` (age, X25519). In the web/worker split only the worker holds it; the web container can seal new values but never open them. A sealed value isn't bound to its URL: a compromised web container can't read a stored key, but it can write `starr.db` and so point a service at another host for the worker to send the key to. Through the API, moving a service needs its key again (below) |
| Admins' TOTP secrets, catalog read tokens (TMDB, StashDB) | Encrypted with `web.key`. Starr refuses a StashDB key whose account can do more than read and vote |
| A member's new password on its way to the media servers | Sealed for the worker, deleted after use or after one hour |
| Members, invitations, requests, follows, notifications, audit log | Plain rows in `starr.db` |
| User name and password of a member's account on a music server, entered to import its past plays | Sealed for the worker together, good for that one import and one hour. Deleted as soon as the server accepts or refuses the login, when the import ends, when the member deletes their plays and with the member; housekeeping deletes what is left over within a few hours (a release from before this feature doesn't: after going back to one, the sealed row stays until you update again). A pre-migration backup made in between keeps its sealed copy until newer ones replace it |
| A member's music plays, only if that member turns receiving on or imports past ones | Plain rows in `starr.db` (song, artist, album, time and, for imported ones, how long it was heard and whether it was skipped). Starr shows them to that member only; an admin has no access, except to those of the member profile they linked with that member's password. Anyone who can read `starr.db` or its backups can read them. The member can download all of them as one JSON file, which is written while it is sent and not kept on the server. Deleted when the member deletes them and with the member; a pre-migration backup keeps its copy until newer ones replace it |
| Which MusicBrainz artists a member plays often, only if they have Starr find that out | The artist names from their plays with the MusicBrainz ID found or picked, or that none fits, when each was last searched for, and while the search runs that they asked for it, in `starr.db`. Shown to that member only, as their plays are. The response cache also holds what MusicBrainz answered for a name, for about a day and without who asked. Deleted when they delete their plays and with the member |
| A member's mixes, only if they turn them on | Which tracks are in them, and why (how often the member played them), in `starr.db`. Shown to that member only, as their plays are; the playlists themselves are in the member's account on the music server. Deleted when they delete their plays and with the member |
| What a member tells their mixes about an artist ("Not this artist", "That was a phase") | The artist's name and when they said it, in `starr.db`. Shown to that member only. Stays when they delete their plays; deleted when they take it back and with the member |
| When a member asked Spotify for their history | The time, in `starr.db`, so that any of their devices shows what they wait for and Starr can ask once, a week later, whether the file has come; and whether it has asked. Deleted when they confirm the import, say they no longer wait, or delete their plays, and with the member |
| A member's upload of Spotify's extended streaming history | The file as uploaded, which also holds IP addresses, countries and device names, in `/config/imports`, readable by Starr's user only. Starr reads time, length, song, artist, album and whether the song was skipped from it and stores nothing else. Deleted when its import ends or is stopped, when the member discards it or deletes their plays, and after a day if they never confirm the import; if the member is deleted or Starr stops halfway, housekeeping deletes it within a few hours. A backup of all of `/config` made in between contains it |
| How the tracks of the music library sound, only if an admin turns the sound analysis on | Per track its tempo, loudness, key, figures on the sound and what a neural network hears in it (about 1,800 numbers, from which the audio cannot be played again), or a code for why it could not be measured, in `starr.db`. The audio is measured while it arrives. Only MP4 files that cannot be read that way go to a temporary file in `/config`, which has no name and is gone when the track is measured or Starr stops. Admins see counts only; logs and reports name no track. Kept when the analysis is turned off or a track leaves the library, deleted when the music server is removed from Starr |
| Catalog responses and images | Cache in `starr.db` and on disk, size-limited; private category images in a separate cache that is emptied when the category is switched off |

Passwords and keys never appear in logs, audit entries, job payloads, error messages or API responses. Neither do the songs and artists a member played.

Moving a service to another server (a different scheme, host or port) needs its API key or login typed again in the same change, so a stored key never follows the URL to a host it wasn't entered for; the same holds for the SMTP password when the SMTP host or port changes. These changes, a new key, creating, suspending, reactivating or removing an admin, and adding or redirecting a notification channel also need a fresh re-authentication (password, plus TOTP when it is on), valid for five minutes.

## Browser and proxy hardening

Every response carries a strict `Content-Security-Policy` (scripts, styles, fonts, images and requests from Starr's own origin only, no framing via `frame-ancestors 'none'`; only while [trailers](https://bitoxo.github.io/starr/categories/#let-trailers-play-in-starr) play in Starr (from 0.17.0), a page may hold a frame of `www.youtube-nocookie.com`), `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin`, `Cross-Origin-Opener-Policy: same-origin` and a restrictive `Permissions-Policy`. HSTS is left to your TLS proxy.

With `STARR_BEHIND_PROXY=true` Starr reads `X-Forwarded-For` and `X-Forwarded-Proto` only from a loopback or private peer address (a proxy on the host or in a Docker network); from any other peer they are ignored. Publish port 7979 only to the proxy, as [the documentation](https://bitoxo.github.io/starr/reverse-proxy/) shows.

`starr.db` with its WAL files, the pre-migration backups, the image cache and members' uploads are created readable by Starr's user only (0600, directories 0700); files from older versions keep their permissions.

## The address for music plays

`/listenbrainz/1/` accepts plays in the ListenBrainz protocol, so that a music server such as Navidrome can send them. It is the one part outside `/api/` that takes data, and it works without a login: a request needs a member's own token, which can only add plays to that member's history. It reads no cookies. Until a member creates a token it accepts nothing; a replaced or revoked token stops working at once, and so does the token of a suspended or deleted member. Requests are limited in size, and with a valid token to 300 plays a minute per member; one member's history holds at most 1,000,000 plays, then further ones are refused. If no member uses it, you can block `/listenbrainz/` in your proxy.

## Uploads of past plays

A logged-in member can upload their listening history as a file, and Starr treats it as hostile. It is written to disk as it arrives (at most 1 GiB, one upload per member at a time, and 4 GiB for all members' uploads together), under a name Starr makes up. An archive is read without unpacking it to disk: at most 1,000 files and 1 GiB of JSON, counted while unpacking; names and paths in it are never used, archives inside it and everything that isn't JSON are passed over, and encrypted ones are refused. At most two uploads are checked at the same time. Nothing is imported before the member confirms; a member who deletes their plays also ends an upload still arriving or being checked. And no error or log quotes the file.

## Past plays from a music server

A member can have Starr read the plays a connected music server recorded for an account, by entering that account's user name and password once. It may be any account whose password they know; what it played ends up in their own history only. Starr logs in with it once (trying up to three more times only if the server doesn't answer), on the server it was entered for: if the admin moves the service to another host meanwhile, the password is not sent there. Starr only reads, and holds the session in memory until the plays are read. An import that is interrupted after the login fails and needs the password again: Starr doesn't keep it to go on by itself. To slow down anyone who guesses other people's passwords through Starr, a member gets five logins an hour and all members together 20, and the worker sends at most one every 10 seconds. Each one leaves an audit entry with the member and the service, without the user name.

## What Starr connects to

Starr sends no telemetry, has no update check and no analytics. Outbound connections go to:

| Host | When |
|---|---|
| The services you connect (Radarr, Sonarr, Lidarr, Whisparr, Jellyfin, Emby, Navidrome, Audiobookshelf) | At the URLs you enter |
| `api.themoviedb.org` | Movies and series: discover, search, details, and once a day each series a member follows (with a TMDB token you provide) |
| `image.tmdb.org` | Posters, backdrops and logos for Starr's image proxy |
| `musicbrainz.org`, or your own mirror instead | Music catalog, about one request per second at most, as MusicBrainz asks (more to your own mirror, see [the mirror guide](https://bitoxo.github.io/starr/musicbrainz-mirror/)). When a member has Starr find out which artists they play often, it searches for the names of those artists, without saying who asked. In the background Starr refreshes Discover's genre lanes, checks each followed artist and label once a day and looks for albums members noted as missing (from 0.17.0); for music without Lidarr it also reads how many tracks an album has (from 0.17.0) |
| `coverartarchive.org`, `archive.org` and its storage hosts | Album covers, when someone sees them; those of Discover's music lanes also ahead of time |
| `api.listenbrainz.org` | Music charts and genre ranking on Discover, the order of album search results, play counts on artist pages and the order of similar artists; it gets MusicBrainz IDs only. The charts and genre ranking are also refreshed in the background |
| `labs.api.listenbrainz.org` | Similar artists, when someone opens an artist page; it gets the artist's MusicBrainz ID only, and Starr keeps the answer for 30 days |
| `api.deezer.com` | Only if you add Deezer: artist, album and song search, album and artist pages, artist pictures and the album charts on Discover, and in the background the albums members noted from Deezer (from 0.17.0). It gets search text and Deezer IDs; Deezer picks the charts by the country of your server's IP address |
| `cdn-images.dzcdn.net` | Only if you add Deezer: its covers and artist pictures, for Starr's image proxy |
| `itunes.apple.com` | Only if you add Apple's podcast directory: podcast search and details, and the feed address when Starr sends an approved podcast to Audiobookshelf |
| `rss.marketingtools.apple.com` | Only if you add Apple's podcast directory: the podcast charts on Discover |
| `is1-ssl.mzstatic.com` to `is9-ssl.mzstatic.com` | Only if you add Apple's podcast directory: podcast covers, for Starr's image proxy |
| Your stash-box (`stashdb.org` and its subdomains by default) | Only if you connect it for the private category, with your own key: its pages and images, and once a day what members follow there |
| Your SMTP server, webhook URLs, Discord | Only if you configure notifications |

Starr also checks every service and catalog you connected when you add or change it, and every 15 minutes (from 0.17.0).

Every HTTP request to a catalog or service carries the User-Agent `Starr/<version> ( https://github.com/bitoxo/starr )`, as MusicBrainz requires. Nothing about you or your members is in it.

Your members' browsers only talk to Starr, with one exception you have to turn on (from 0.17.0): [trailers in the detail view](https://bitoxo.github.io/starr/categories/#let-trailers-play-in-starr) load YouTube's player from `www.youtube-nocookie.com` once a member starts one, and their browser then contacts YouTube and Google. Posters, covers and logos go through Starr's image proxy, and fonts are bundled. External links (trailers on YouTube, the JustWatch credit, attribution links, "Open in" your servers and, from 0.17.0, pages of the documentation on `bitoxo.github.io`) open only when someone clicks them.
