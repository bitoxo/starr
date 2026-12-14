# Changelog

All notable changes to Starr. Versions follow [SemVer](https://semver.org/); before 1.0.0 minor versions may break.

## Unreleased

### Changed
- Music needs a MusicBrainz service (the public server or your mirror), as the music catalog or just connected under Services. Starr no longer falls back to a built-in client for `musicbrainz.org` that you couldn't see under Services and that ran without a cache: every MusicBrainz request now goes through your service, with its cache, status and limit. Deezer stays an optional second catalog on top. **If you run music on Deezer alone without a MusicBrainz service, add one under Services after updating:** until then music isn't ready (members don't see it in Discover or search and can't make new requests or follows, the daily follow check skips music; requests already waiting can still be approved), and Media → Categories → Music shows why with a link to Services. Removing the MusicBrainz service now says that music needs it. API: `CategorySettings` gains `musicbrainzNeeded`. No database migration.

- Following an artist works like in a streaming app: one "Follow" button in the artist's header (de: „Folgen“) turns into "Following" („Folge ich“) the moment you tap it, and the same button unfollows. No switch, no long hint and no toast on success; beside the button a short line says what following brings, from the release types your admin offers for music ("New albums and EPs", "New albums, EPs and singles"). A follow is stored right away without asking MusicBrainz, so a slow or overloaded MusicBrainz no longer makes following fail; the new background job `follows.record` (Admin → Runs: "Record followed artists and labels") looks the artist or label up afterwards and tries again while MusicBrainz is unavailable. Until then the follow is listed under the name the page showed (an ID MusicBrainz doesn't know stays under that name). Label follows are stored the same way and keep their switch. API: `POST /api/v1/follows` takes an optional `name` and no longer answers `catalog.unavailable` for artists and labels; `DiscoverCategory` gains `releaseTypes`. No database migration.

- Artists show one picture everywhere: in search, in their page's header (which drew only initials until now), and in your follows. With Deezer as a music catalog and the artist known to it, that is Deezer's artist picture, else the cover of their newest album, else their initials. Deezer's picture is forwarded when shown and never saved to disk or the database (Starr keeps only which Deezer artist is which MusicBrainz ID); which picture belongs to an artist is kept in memory for up to a day, so pages full of artists cost few Deezer requests; a followed artist gets their album cover when Starr records the follow, and follows recorded without one get it at their next daily check. Music requests belong to their albums: under Requests a request for one album is named by the album and opens it, with its progress; a request for several links each album; the artist page no longer lists each album's progress but says "2 albums requested" with links to those albums. A withdrawal from an album page names all albums of that request. The short note that tells same-named artists, albums or labels apart (e.g. "English rock band") now sits small beside the name instead of as a paragraph, and the album and artist pages drop their standing hints ("Pick albums…", "You can withdraw…"). API: `UnitJourney` gains `albumTitle`; an artist's `cover` (artist page, follows, search cards) may be `deezer:artist-id:<id>`, and the image proxy serves `/api/v1/images/deezer/{size}/artist-id:<id>`. No database migration.

### Fixed
- An album your music library has only some tracks of now shows as "Partly available", and can be requested so Lidarr fetches the rest, whichever music catalog answers. With Deezer as music's priority 1 or only catalog, the album page compared nothing and said "Available"; it now counts the album's tracks by MusicBrainz's count when Starr has stored one, else by the catalog showing the page (Deezer's count is read live and never stored; a Deezer edition may count a few tracks differently). Cards in search, Discover, label and artist pages count the same way where their list carries a track count (Deezer's search and charts do). MusicBrainz's lists carry none, so there an album the library has tracks of shows as "Partly available" unless Starr stored its count with a request; its own page tells whether it is complete. An artist counts as partly available while one of their albums does. Cards no longer call an album "Available" without a track count to back it. Requesting albums from an artist page reads the track count of each album the library already has some of (up to ten per request), so a partly present album is no longer skipped as available. No API change, no database migration.
- Members no longer read service names or "catalog" in music and shared texts: errors say plainly that something can't be loaded or requested right now ("Try again in a moment") instead of naming TMDB or MusicBrainz and pointing to Services or the source, and an album or artist MusicBrainz doesn't know yet just says it can't be requested yet. The "Add it to MusicBrainz" links, with a short why, now show only to an admin in member view. Admins still read the detailed error: that a catalog failed and where to fix it (no longer always calling it TMDB), or which service a request needs. The German texts use one word per thing (Album instead of "Platte", Track instead of "Titel", "Zusatz" for an artist's disambiguation), and members see the private category as "Private" everywhere. No API change, no database migration.

## 0.10.1 — 2026-12-13 · Fixes for Discover settings, service removal and Lidarr

### Added
- A service can now also be removed from its own dialog: open it under Admin → Services (by its name or Edit) and choose "Remove service". Until now removing needed the trash icon at the end of its row, which can sit off-screen on narrower windows. It asks for confirmation the same way (typing the name when a category uses the service). No API change.

### Fixed
- Media → Categories → Music → Discover: saving the release types with Singles ticked no longer leaves the form unsaved (which kept asking before you could leave the page). The form now compares the types regardless of the order they were ticked in, and continues from what was saved; the movie and series relevance form does the same. With Deezer as music's priority 1 the preview beside the form now shows Deezer's album charts, as Discover does, instead of staying empty; the release types don't filter them. API: `POST /api/v1/services/{id}/catalog/preview` returns Deezer's charts for a Deezer catalog. No database migration.
- Albums requested for an artist that wasn't in Lidarr yet are now searched right after the add: Starr added such artists to Lidarr unmonitored, so Lidarr never searched their albums and the request showed as not monitored. New artists now stay monitored with only the requested albums monitored; the artist's new releases are still not monitored automatically. Artists added before this fix stay unmonitored in Lidarr, since Starr never changes an existing artist: switch them on in Lidarr and search their missing albums there.

## 0.10.0 — 2026-12-13 · Music without waiting on MusicBrainz

Music no longer stops when MusicBrainz is overloaded. You can add Deezer as a second music catalog (optional, no account or key) and choose under Media → Categories → Music which of the two comes first; members just see music, not which service answered. Search, album and artist pages fall back to the other catalog, requests no longer need MusicBrainz search, albums MusicBrainz doesn't know yet say so with a link to add them, and Discover gains a "Charts" lane. Nothing from Deezer is stored; Starr keeps only which Deezer title is which MusicBrainz ID. One additive database migration.

### Added
- Discover's music has a "Charts" lane whenever Deezer is a music catalog, whatever its priority; with Deezer as the only music catalog it is music's only lane. It shows Deezer's album charts, read live on every view and never stored (Deezer picks the country by your server's IP). Albums Starr has mapped to MusicBrainz show with their request status; the others open Deezer's view as in search, and are looked up in MusicBrainz in the background (at most every ten minutes) so later views show more of them mapped. When Deezer fails the lane stays empty and the rest of Discover loads. API: `DiscoverList` gains `charts` (`GET /api/v1/discover/music/charts`, one page, no filters). No database migration.
- Music's two catalogs, MusicBrainz and Deezer, now go by a priority you set under Media → Categories → Music ("Make priority 1"; the music relevance moves along). Search and album and artist pages ask priority 1 first and priority 2 when it fails; with Deezer first, a title Starr has mapped to MusicBrainz still opens as its MusicBrainz page, with Deezer's data, and can be requested. Labels, genre and ListenBrainz lanes and MusicBrainz genres come from MusicBrainz whenever it is a catalog, and requests and follows always read MusicBrainz. Deezer can also be the only music catalog: requests and artist follows then read MusicBrainz by lookups only, never by search, from your MusicBrainz service if you have one (a mirror counts), otherwise from the public `musicbrainz.org` at its public limit; there are no labels (pages, links or follows), no genre or ListenBrainz lanes, no MusicBrainz genres and no "Show all" on artist pages. API: Deezer roles take a music relevance; `fallback` knows `deezerFirst`; `ArtistDetails` gains `showAll`; label follows are refused with `follows.not_followable` when Deezer is the only music catalog. No database migration.
- With Deezer as a music catalog, album and artist pages keep working while MusicBrainz is overloaded or unreachable: a page MusicBrainz can't answer shows Deezer's data instead, read live, for albums and artists Starr has mapped to Deezer before. An album keeps its request button: while MusicBrainz can't be reached the request says so and can be sent again once MusicBrainz answers. An artist page shows Deezer's albums, the mapped ones as MusicBrainz albums with their request status; albums MusicBrainz knows but Starr hasn't mapped yet are looked up in the background and show mapped on the next visit. Mappings follow MusicBrainz: when it merged a release group or artist into another, the mapping moves along when the page is opened; when it deleted one, the Deezer title is mapped afresh next time. While MusicBrainz asks Starr to pause, opening a Deezer album skips the barcode search and tries again next time. API: `AlbumDetails` and `ArtistDetails` gain `fallback` (`musicbrainzUnreachable`, or `null`). No database migration.
- Deezer results become requestable: opening a Deezer album or artist maps it to MusicBrainz, by MusicBrainz's link to the Deezer page or by the album's barcode (never by name), and opens the MusicBrainz album or artist page in its place, with the request button. One MusicBrainz doesn't know yet opens Deezer's view, says that Lidarr can only fetch what exists in MusicBrainz and links to adding it (MusicBrainz's "Add release" page, or Harmony's import of the Deezer release); Starr asks again after a day for albums out within the last 60 days, otherwise after two weeks; a member waits at most 20 seconds for the mapping. Search shows mapped results under their MusicBrainz ID with their request status. Starr stores only the mapping (Deezer ID to MusicBrainz ID), never Deezer's data. Album requests now read MusicBrainz by lookups only (the album and its artist) and no longer depend on MusicBrainz search; when the lookups fail too, the request says MusicBrainz can't be reached (`requests.musicbrainz_unreachable`, 503). API: `AlbumDetails` and `ArtistDetails` gain `musicbrainzMatch` (`found`, `notFound`, `unknown`; Deezer views only) and `musicbrainzId`. Database migration: new table `deezer_mapping` (additive).
- Deezer as an optional second music catalog for faster search: add it under Services (no account or key; the dialog sums up Deezer's API terms, private and non-commercial use with no local copies, links them and asks you to accept them) and as a catalog of Media → Categories → Music. Members aren't told which service a result comes from; Deezer and its terms are named on the About page. Nothing from Deezer is stored: no cache, covers are passed through Starr's image proxy with `Cache-Control: private, no-store`. Starr uses one Deezer, keeps to 25 requests per 5 seconds and sends its User-Agent and nothing else. API: service types return `termsUrl` and `POST /api/v1/services` takes `termsAccepted` (required for Deezer, `validation.terms_not_accepted`; a second Deezer is refused with `services.deezer_exists`); search cards, `GET /api/v1/albums/{id}` and `GET /api/v1/artists/{id}` know `deezer:<id>` (read paths only: requests and follows refuse it); `GET /api/v1/images/deezer/{size}/{ref}`. No database migration.

### Fixed
- Search no longer looks empty when a catalog is down: if MusicBrainz (or TMDB) does not answer while the other catalogs do, the category's tab says "Music search is unavailable right now. Try again in a moment." with a retry instead of "No music for …", and "All" shows the same note beside the other results. A brief MusicBrainz overload (a 503 with a short pause) is waited out and asked once more before the search gives up. API: `GET /api/v1/search` returns `unavailable`, the categories whose catalog could not be searched; it still fails with `catalog.unavailable` when every catalog failed.

## 0.9.1 — 2026-12-12 · Polish

### Changed
- The web UI no longer uses a monospace font: years, runtimes, dates, counters, usernames, URLs and codes are set in the same typeface as the text around them, with numbers that still line up in tables and lists. Column headers and small labels stay uppercase, slightly bolder and more widely spaced. The UI loads one font less.
- Hover cards of albums, artists, labels and podcasts show what is inside instead of a blurred cover: the cover small at the left beside the type, title and artist or author, then the first tracks of an album or the newest albums of an artist or label (when Starr already loaded them), then the facts: release date, track count, label and genres; a podcast's newest episode, episode count and genres; a label's type, country and years active. Three facts or more read as a ruled sheet, fewer as chips. Movies and series keep their backdrop. A label's card and info strip no longer offer Request (labels are never requested; it only led to an error). No extra requests to MusicBrainz or Apple. API: search and list cards (`TitleCard`) carry `secondaryTypes` (albums), `episodeCount` and `explicit` (podcasts), and `labelType`, `country`, `dissolved` and `ended` (labels).

### Fixed
- Polish: dropdowns have their own chevron, inset and centred like the text of input fields, and are 44 px high below 1024 px; a Discover preview card's shadow grows with the card instead of popping in at the end; short pages such as Podcasts no longer scroll into empty space; the tab bar of the detail view no longer scrolls on its own and swallows the scroll wheel; a watch provider without a logo shows a rounded square like the logos beside it, not a circle.

## 0.9.0 — 2026-12-12 · Quotas and labels

For admins: you can now give each category a request quota (a number of new movies, seasons, albums, scenes or podcasts per rolling number of days), with exceptions per member. Over the quota nobody is blocked: the request waits for your approval instead of going through on its own, Needs you says "Over quota", and members see their allowance before they ask. Quotas start unlimited, so nothing changes until you set one. Music gains labels: label pages, links from albums, and label follows that request a label's new albums (at most 10 a week per follow, adjustable). Albums that MusicBrainz knows before Lidarr's metadata does no longer fail: Starr retries daily for up to 30 days. Additive database migrations; 0.8.0 still runs on the same data if you need to roll back.

### Added
- Admins can set request quotas: under Media → Categories → (a category) → Quota a default for every member (unlimited until set, so nothing changes on upgrade), and on a member's page their own setting per category: the category default, unlimited, or their own number of requests per 7 days, 30 days or any 1 to 365 days. A quota counts each new movie, season, album, scene or podcast a member's request starts, including requests made by their follows; joining a download that is already approved or running is free. Over the quota nobody is blocked: the request waits for an admin's approval instead of being approved automatically. Requests already made stay as they are when a quota changes. The member page shows how much of the quota each member used. Audiobooks have no requests and no quota. API: `PUT /api/v1/categories/{category}/quota` and `PUT /api/v1/members/{id}/quotas/{category}`; category settings return `quota`, member details `quotas`; values out of range are rejected with `validation.quota`.
- Admins see why a request waits when a quota held it: Needs you, the request list and its detail, and the admin notification (bell, email, Discord) say "Over quota: 5 of 5 in the last 7 days" for each movie, season, album, scene or podcast that request mode `auto` would have approved but the member's quota did not, with the usage as it was when they asked (the detail names it per item; a request that also waits for another reason is not marked as a whole, and private requests stay neutral until unlocked). Approving works as before. Follows' requests are marked the same way; requests from members in approval mode, attachments and requests made before this release carry no marker. API: admin request items return `overQuota` (`used`, `limit`, `days`), admin notifications `quota`. Additive database migration; the previous release still starts on it.
- Members see their quota before they request: where they request a movie, seasons, albums, a podcast or scenes, Starr shows "3 of 5 used in the last 7 days", and once the quota is used up "This one needs approval: you have used 5 of 5 movies in the last 7 days; the next one is free on Wed, Dec 16" (for several seasons or albums: how many still fit). Profile → Account gains "Your allowance" with every category that has a quota, what is used and, at the limit, when the next one is free. Categories without a quota show nothing; members whose requests wait for approval anyway see it as information only. Joining a download another member's request already started does not count; for something another member asked for that may still wait, Starr says the request may need approval. API: `GET /api/v1/me/quotas` (the private category only while it is unlocked).
- Music labels: search finds labels beside artists and albums, and the label on an album page opens the label's page: its country, type and years active, and its recent albums, newest first (the albums of the label's newest 200 releases in MusicBrainz that are of your music category's release types; compilations, live, remix and DJ-mix records and "Various Artists" samplers are left out). Each album shows its status as on its own page and opens it; labels themselves are never requested. A label page costs up to four MusicBrainz requests the first time (about four seconds on the public server) and is kept for a day. A music search asks MusicBrainz once more (for labels) per page it hasn't cached; when that request fails, the search still shows artists and albums. API: `GET /api/v1/labels/{id}`; search results and title references know the kind `label`; album details carry `labelId`; a request for a label is rejected with `validation.kind`. The database gains the catalog kind `label` (a table rebuild, no data changes); 0.8.0 still runs on the same data.
- Members follow music labels: the switch on a label page asks for every new album on the label in the member's name, with their request mode and quota, from the day they follow on (no back catalogue). An album counts when it is one of the label's own records (your music category's release types, no compilations, live or remix records, no "Various Artists" samplers) and was first released after the follow date, so reissues of older records never count. Each album is requested under its artist and goes to Lidarr like a request from the album page. A label follow asks for at most 10 new albums a week, oldest first; admins change the limit under Media → Categories → Music → Follows (1 to 100), the follow shows how many more there were and the member is told once a week (by email too if they choose it in their notification settings). Requests, their status and the notification say "New on label …", linked to the label. An album whose artist MusicBrainz cannot return right now waits for the next daily check without holding up the rest. The follows page lists labels beside series and artists. API: `POST /api/v1/follows` takes the kind `label`; follows return `weeklyCap` and `cappedAlbums` for labels; label details return `followable`; member requests return `followLabel` and `followLabelId`; journey steps carry the note `new_on_label` with the label in `detail`; notifications carry `label`; the music category's catalog returns `followCapPerWeek` and takes `PUT …/follow-cap`. No database migration.

### Changed
- An album Lidarr cannot add yet because its metadata does not know the release (new albums can reach Lidarr's metadata hours to days after MusicBrainz) no longer fails at once: Starr tries again once a day for up to 30 days, shows it as waiting with the day (members: "known in the music data, day n of 30"; admins: "waiting for Lidarr's metadata, day n of 30"), and tells the admins only if it still fails after that. Other albums of the same artist go out without waiting for it. API: acquisitions carry `metadataWaitDay`, journey steps the note `awaiting_metadata` with `waitDay`. The database gains one nullable column; 0.8.0 still runs on the same data.

## 0.8.0 — 2026-12-11 · Deutsch

For admins: Starr now speaks German as well as English. Each member and admin picks their UI language under their account settings (members: Profile → Account; admins: Security); before signing in, Starr follows the browser. Existing accounts stay in English until their owner switches; new members start in the language their invitation page was shown in. Notification emails follow each recipient's language. A new instance setting under Media → Categories → Movies or Series → Discover sets the language of movie and series data from TMDB (titles, overviews, posters) and of Discord messages. No database migration; 0.7.0 still runs on the same data if you need to roll back.

### Added
- Admins set the language of movie and series data: titles, overviews and posters from TMDB come in the chosen language (English, Deutsch and 21 more), for the whole instance, under Media → Categories → Movies or Series → Discover. Where TMDB has no translation, Starr shows English (titles, overviews, episode names); posters without a version in that language are TMDB's default ones. Genre names on Discover cards stay English for now. The sign-in page shows posters again once members have browsed Discover in the new language. Each person's UI language stays their own. Lists and pages switch at once; titles already requested or followed keep their stored title until Starr next refreshes them. API: `GET`/`PUT /api/v1/catalog/content-language` (other values are rejected with `validation.content_language`). No database migration.
- Starr speaks German: each member and admin picks their language under their account settings (Profile → Account; admins under Security), and the page switches at once. Before signing in, Starr follows the browser. Notification emails arrive in the recipient's language: members get theirs in their own, a test email in the language of the admin who sent it, and emails to the admin address in the admins' language when all active admins chose the same one (otherwise English). Discord messages follow the instance's language of movie and series data when Starr speaks it (otherwise English); webhooks stay English. The German strings load only for people who use them.
- Groundwork for more UI languages: each member and admin has a UI language saved with their account, and before sign-in Starr follows the browser's language. API: `GET /api/v1/auth/me` and `GET /api/v1/me` return `language`; `PATCH /api/v1/me` (now also without `displayName`) and the new `PATCH /api/v1/admin/me` change it, and `POST /api/v1/invitations/{token}/accept` takes the language the invitation page was shown in. Languages the UI does not ship are rejected with `validation.language`.

## 0.7.0 — 2026-12-10 · Faster music

For admins: music pages get quicker without anything to switch on. An artist page asks MusicBrainz once for the albums and EPs of your music category (everything else behind "Show all releases") and opens at once on repeat visits, refreshing in the background; album searches and artist pages can be ordered by ListenBrainz listens; the Discover music lanes and their covers are prepared by the twice-daily background refresh. Only MusicBrainz IDs go to ListenBrainz, never search text or member data. If you run your own MusicBrainz mirror, Starr now lifts the one-request-per-second throttle for it; see the new mirror guide. No database migration; 0.6.1 still runs on the same data if you need to roll back.

### Added
- Artist pages can order each group by "Most played": Starr reads the artist's listen counts from ListenBrainz (one request, sent alongside the MusicBrainz ones with only the artist's MusicBrainz ID, cached for a day) and, in that order, shows the plays beside the year. If ListenBrainz is slow or down, the page waits at most two seconds for them and then appears without them. `GET /api/v1/artists/{id}` returns `listens` per album (`null` when unknown).

### Changed
- Artist pages that anyone opened before open at once: Starr keeps an artist's discography for a month and shows the stored copy straight away; once it is a day old, Starr refreshes it from MusicBrainz in the background, so new albums still appear within about a day. If MusicBrainz is slow or down, the page shows the stored copy. The daily check for new albums of followed artists still uses only a discography fetched within the last day.
- Album search results come most listened first: Starr asks ListenBrainz for the listen counts of the albums MusicBrainz found (one request with only their MusicBrainz IDs, never your search text, also with your own MusicBrainz mirror) and orders them by it, so a common word like "blue" no longer puts obscure releases on top. Artists keep MusicBrainz's order. If ListenBrainz is slow or down, the search waits at most two seconds and answers in MusicBrainz's order.
- The music lanes on Discover and the music category page open faster: the twice-daily background refresh now also prepares Trending, Fresh releases and Popular and fetches the covers of every lane (up to 200 per run), so members get lanes and covers from Starr's cache instead of waiting for ListenBrainz and the Cover Art Archive. In a split setup the Cover Art Archive budget is shared between web (70 %) and worker (30 %).
- Artist pages load faster and show albums and EPs first: Starr asks MusicBrainz once for the releases of your music category's types instead of reading up to 300 release groups, and "Show all releases" loads the rest only when pressed. Following an artist and the daily check for new albums use the same cheaper read. An artist with no albums or EPs shows all its releases right away.
- `GET /api/v1/artists/{id}` returns only the releases of the music category's types (all releases for an artist without any); `?all=true` returns the whole discography as before.
- Music is faster with your own MusicBrainz mirror: when the MusicBrainz service's URL points at any host other than `musicbrainz.org` or its subdomains, Starr sends it up to 10 requests per second (burst 5) instead of one, shared between web and worker in a split setup. `musicbrainz.org`, ListenBrainz and the Cover Art Archive keep their limits. There is nothing to switch on; the new guide [docs/musicbrainz-mirror.md](docs/musicbrainz-mirror.md) explains the mirror setup and lists every service Starr contacts for music.

## 0.6.1 — 2026-12-10 · Security updates

### Security
- The database uses SQLite 3.54.1 (was 3.51.3; libsqlite3-sys 0.40.0 via sqlx 0.9.1), fixing RUSTSEC-2026-0459: a crafted write-ahead log (`-wal`) file next to the database could make SQLite return stale bytes from memory. Only someone who can already write files in `/config` could plant one.
- age 0.13 fixes two advisories in the library that seals stored credentials and TOTP seeds: timing side channels in crypto-bigint (RUSTSEC-2026-0387, in P-256 code Starr does not use) and an AVX-512 arithmetic bug in curve25519-dalek (RUSTSEC-2026-0620, needs a backend Starr's builds do not enable). Starr keeps its X25519 keys; secrets sealed by earlier releases still open.

## 0.6.0 — 2026-12-10 · Podcasts

For admins: Starr now speaks to Audiobookshelf. Two new categories, Podcasts and Audiobooks, arrive switched off. Connect Audiobookshelf (2.26 or newer) to map its libraries, manage member accounts as on Jellyfin, Emby and Navidrome, and take podcast requests: members discover podcasts through the Apple Podcasts directory (no key), request them, and after your approval Starr subscribes them in Audiobookshelf and downloads the newest episode. Starr never deletes podcasts or episodes. Audiobooks get accounts and availability; audiobook requests are not part of this release. The update migrates the database; 0.5.1 still starts on it if you need to roll back.

### Added
- Two new categories, Podcasts and Audiobooks, are listed under Categories and in a member's categories, switched off.
- Audiobookshelf (2.26 or newer) can be connected under Services for the Podcasts and Audiobooks categories: Starr checks its API key (an admin user that can see all libraries, tags and explicit content, otherwise it says what is missing), suggests updating below 2.38.0 for its access-control fixes, maps its podcast libraries to Podcasts and its book libraries to Audiobooks only, and keeps track of what they hold.
- Audiobookshelf accounts appear in the accounts overview like those of Jellyfin, Emby and Navidrome: every user with its type, active state and library access, admins and root marked and never offered to a member, Starr's own account marked as such, and a name that differs only in case (`ALICE` for the member `alice`) counted as taken. You decide per member (link, create, no account) as for the other servers.
- Starr creates and manages member accounts on Audiobookshelf like on Jellyfin, Emby and Navidrome: once you take Audiobookshelf live, members get an account with exactly the libraries of their categories and sign in with their Starr password, suspended members are locked out at once, adopted accounts switch to the Starr password when their owner chooses, and Audiobookshelf shows up in members' My services. Admins and root are never touched, a name that differs only in case is never created twice, and Starr refuses to go live while its API key's user is no admin or cannot see every library, tag and explicit item. Audiobookshelf keeps devices signed in on a password change and lets them back in after a reactivation; the accounts page says so, and only deleting the account there ends an old device's access.
- A member is no longer suggested for an account when the server has two accounts of that name differing only in case.
- The libraries and accounts of a media server appear right after it is assigned to a category, without a manual scan; "Scan again" in the library picker now scans only that server.
- Members can discover and search podcasts: connect the Apple Podcasts directory under Services (no key needed) as the Podcasts catalog, pick its country, and Discover shows that country's top podcasts, search finds podcasts, and a podcast's page shows its publisher, genre, episodes, a link to Apple Podcasts and whether it is already in your Audiobookshelf library. Artwork goes through Starr's image proxy.
- Admins can set Audiobookshelf as the source of the Podcasts category and pick the podcast library and folder where Starr will subscribe podcasts. The same Audiobookshelf can serve as source and media server. A podcast in Audiobookshelf now counts as available only once it has a downloaded episode.
- Members can request podcasts from a podcast's page. Requests work as for movies: one per podcast, approved per member and category, shared when two members ask for the same one. After approval Starr subscribes the podcast in Audiobookshelf with auto-download on and downloads its newest episode once; the request is ready to listen to as soon as an episode is there. A podcast already in Audiobookshelf is not subscribed again, and removing a request only turns off the auto-download Starr turned on itself; Starr never deletes podcasts or episodes. Such a podcast shows as partly available and can be requested again, which turns its auto-download back on; one whose auto-download someone else turned off stays available and untouched. If Audiobookshelf stops downloading a podcast because its feed keeps failing, admins are told. Podcast writes wait while Audiobookshelf's writes are paused and show as held.

### Security
- lettre 0.11.26 fixes five advisories (RUSTSEC-2026-0665 to RUSTSEC-2026-0669) in the mail library Starr sends notification e-mails with: header and SMTP command injection through line breaks, a quadratic line-ending conversion and two issues in parts Starr does not use (the file transport, WebAssembly boundaries). serde 1.0.229, which was yanked, is replaced by 1.0.230.
- serde_json 1.0.157 fixes two advisories (RUSTSEC-2026-0649, RUSTSEC-2026-0650): deeply nested JSON, for example in a reply from a connected service, could overflow the stack while parsing, and a `RawValue` read from a map skipped JSON validation (Starr does not use `RawValue`).

## 0.5.1 — 2026-12-07 · Ready for new categories

### Fixed
- After going back from a later version to this one, data in a category this version does not know (such as one the later version added) no longer breaks invitations, held titles or source lists, and saving a member's categories keeps it; this version leaves such data out of sight and untouched.

## 0.5.0 — 2026-12-06 · Checked before applied

For admins: a changed service URL or API key is now checked before Starr switches to it, so a typo no longer takes a working service down; writes look and work the same on every admin page; and text renders at its intended size. Two API changes come with it: a service's new URL or credential waits as `candidate` until its check passes, and services carry `writes` instead of `mode`, `writesPausedAt` and `writesPausedBy`. Scripts that read those fields need updating.

### Added
- The private scene page shows performer portraits.

### Changed
- Text renders at its intended size, about 7 % larger than before (body text 15 px instead of 14), and widths sized to fit text (page width, dialogs, cover grids) grow with it; spacing and touch targets are unchanged.
- A changed service URL or API key (or login) is checked before Starr uses it: if the check fails, the service keeps working with its previous settings and the dialog says "Not applied" with the reason, to edit or discard the change. A change left behind shows on the Services page as "Change not applied" with Discard. "Check now" checks a waiting change again. A new name or public URL still saves at once. API: `PATCH /api/v1/services/{id}` no longer applies a new `baseUrl` or credential at once (the response still shows the old values); services carry a `candidate` while a change waits for or failed its check, and `DELETE /api/v1/services/{id}/candidate` discards it.
- Writes look and work the same on Services, Categories, Accounts and the Inbox: one control with the same words everywhere (Plan only, On, Paused, Waits for you (n)), who paused them, and where to act. Sources are paused and resumed with the switch on Services and now also right in a category's source row; media servers' account writes still go live, resume and get approved only with the plan in view on Accounts, with the same password and two-step checks as before. "Waits for you" counts the held titles and stops, a plan waiting for approval and failed account writes, as the Inbox lists them, and opens the Inbox. The never-used "Mode: Probe only" is gone. API: services no longer carry `mode`, `writesPausedAt` and `writesPausedBy`; they carry `writes` (`kind`, `state`, `waiting`, `pausedAt`, `pausedBy`, `automatic`) instead.

### Fixed
- The preview card that opens when hovering a cover now grows smoothly out of the cover instead of jumping open and shut; in Safari it also no longer stutters when its glow fades in.
- In Safari, opening and closing a title's details and changing the slide in the Discover and category heroes no longer stutter while the blurred colour behind them fades.

## 0.4.4 — 2026-12-05 · Newer service versions

### Security
- Email notifications (SMTP) use lettre 0.11.25, fixing six advisories (RUSTSEC-2026-0560 to 0565): a man-in-the-middle could forge the mail server's replies after STARTTLS, a bare CR or LF in a message could inject SMTP commands, an address with a quoted local part was delivered to a different address, and a malicious mail server could make mail sending panic or exhaust memory.
- url 2.5.9 and cookie 0.18.3 fix two further advisories (RUSTSEC-2026-0592, RUSTSEC-2026-0594) that do not affect Starr in practice.

### Fixed
- Starr no longer blocks writes for service versions newer than it was tested with (e.g. Radarr 7); only a minimum version is checked. Requests that failed for this reason can be retried; the service's warning clears with its next check. API: `testedVersions` on service types is replaced by `minVersion`.

## 0.4.3 — 2026-11-13 · Faster music pages

### Fixed
- Album cover grids load up to three times faster on a cold cache: only the request to the Cover Art Archive counts against its budget of 4 per second, no longer the two redirects to archive.org and its storage host.
- Typing in the search no longer leaves stale searches waiting in MusicBrainz's queue: a search the text has moved past is cancelled instead of waiting its turn, and music search results are cached for a day instead of an hour.
- A 503 without `Retry-After` from MusicBrainz, ListenBrainz, the Cover Art Archive or StashDB pauses that service for 2 seconds instead of 10; a `Retry-After` is still honoured (up to an hour).
- The music lane "Trending this week" shows each album once; an album listed twice in ListenBrainz's weekly statistics appeared twice.

## 0.4.2 — 2026-11-10 · Jellyfin 12.4

### Fixed
- Jellyfin 12.4 is accepted; account changes were refused as an untested version.

## 0.4.1 — 2026-11-10 · Security hardening

Fixes from a security review before the public launch. Admins will notice two things: moving a service to another server asks for its API key (or login) again, and a few sensitive changes ask for the password (and TOTP code) once more.

### Security
- A service's stored API key or login no longer follows a changed URL: when the scheme, host or port changes, the credential has to be entered again in the same change. Path changes on the same server keep it. The stored SMTP password likewise needs re-entering when the SMTP host or port changes.
- Changing a service's URL or credential, creating, suspending, reactivating or removing an admin, and adding a notification channel or changing where one sends (webhook URL, SMTP server or password) need a fresh re-authentication, like going live with account writes.
- A failed pre-migration backup no longer leaves an empty file that would count as the backup on the next start.
- Every response carries browser security headers: a strict Content-Security-Policy with `frame-ancestors 'none'`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Cross-Origin-Opener-Policy` and `Permissions-Policy`.
- With `STARR_BEHIND_PROXY=true`, `X-Forwarded-For` and `X-Forwarded-Proto` count only from a loopback or private peer; a client reaching port 7979 directly can no longer choose its throttling address or claim https.
- `starr.db`, its WAL and shared-memory files, pre-migration backups and the image cache are created 0600 (directories 0700). Existing files keep their permissions; `chmod 600 config/starr.db*` tightens an older install.
- `cargo deny`, `cargo audit` and `pnpm audit --prod` run in CI (`just audit`); three advisories without a fix are accepted with reasons in `deny.toml`.

### Changed
- The split compose example and the install guide's proxy snippets publish `127.0.0.1:7979:7979` with `STARR_BEHIND_PROXY=true`.
- The compose examples drop `TZ`: Starr doesn't read it.

## 0.4.0 — 2026-11-09 · Phases 3–4: music, private category · UI v1

Music joins movies and series: members request albums and follow artists, Lidarr acquires, Navidrome and the music libraries of Jellyfin/Emby report availability, and Navidrome accounts are provisioned like Jellyfin and Emby. An optional private category for adult content sits behind a privacy gate and stays invisible to members the admin has not entitled; admins see neutral rows until they unlock. The web UI is rebuilt from an audit of the 0.3.0 interface. 0.4.0 is the version the public launch starts from; 1.0 follows once Starr has run stably in real installs for a while.

### Added
- **Music catalog**: MusicBrainz for search, artists, albums and tracklists, ListenBrainz for Trending, Fresh releases and Popular, album covers through a Cover Art Archive proxy; no API key needed; Starr identifies itself with a fixed User-Agent and keeps to 1 request per second (#48, #49).
- **Lidarr source**: albums are added and monitored one by one, never the whole artist; a stop unmonitors exactly the album; metadata profile per category with a warning when it drops albums or EPs; tested against Lidarr 3.1.6 (#50, #51).
- **Album requests**: request one or more albums from the artist or album page, with the same approval, withdraw, revoke and writes-paused rules as seasons (#52).
- **Music availability and Navidrome**: availability and "Open in" from Navidrome and the music libraries of Jellyfin/Emby, matched by MusicBrainz release group; albums no music library lists show up in the admin Inbox (#54, #77).
- **Artist follows**: new albums of a followed artist are requested in the member's name; follow checks are spread over the day (#55).
- **Navidrome accounts**: listing, adoption, create, libraries, password and delete through the existing safe-mode gate; Navidrome has no disable flag, so disabling sets a random password and only the member's next password unlocks the account (#57).
- **Private category (adult)**: off by default; switching it on requires an operator statement; members see it only when entitled and after unlocking it for their session (it closes after 30 idle minutes); admins see neutral rows until they unlock; hidden rows answer "not found", never "forbidden" (#56).
- **StashDB catalog and Whisparr source** for the private category: StashDB accepts read-only keys only; Whisparr v3 (tested from 3.1.0.2088, below 4.0) is the only acquisition path; scene requests with the usual approval flow; performer and studio follows with a weekly cap per follow (default 10) (#58, #59, #61, #62).
- **Discover home**: a hero with the mixed top 10, cover rows with a preview card on hover and an info strip for keyboard and touch, search with category filters (#76, #89, #91, #93).
- **Category pages** for movies, series and music: top 10, "On \<provider\>", genres, top rated, new episodes this week, upcoming, music genre lanes ranked by ListenBrainz listens, and a filterable "See all" grid (#71, #75, #78).
- **Detail overlay** for movies, series, artists and albums, with tabs for seasons and episodes, tracks, cast, details and discography (#79).
- **Member pages**: Requests grouped by phase (on its way, waiting for approval, ready, closed) with a progress bar; a paged notification list; My services says what each account waits for (#80, #90, #92).
- **Private area** with its own browse, search, requests, following and scene pages (#82, #84).
- **Admin Inbox**: one list of what needs an admin (decide, fix, paused, setup) with a detail panel; undo for a fresh approval while nothing went to the source; Requests and Downloads as filterable tables (#77, #94).
- **Admin pages**: members, invitations and admins as searchable tables; own password and sessions; run filters by job and outcome; About lists data sources and licences (#81, #86).
- **Sign-in and onboarding**: "Forgot your password?" page, set-password links checked on load, a poster wall on the login page from the cached Trending lists (never the private category) (#83).
- `STARR_ADULT_IMAGE_CACHE_MB` (default 256) limits the separate image cache of the private category (#59).

### Changed
- New navigation: collapsible sidebar, bottom tab bar on phones, grouped admin sections; old admin URLs redirect (#73).
- One state vocabulary across chips, journeys, admin labels and notifications; requests not yet sent to their source show as "Queued" to admins (#74).
- Admins confirm consequences before they happen: changing a source's URL, removing a source, a catalog or a watch-in server; source settings are kept and come back when that instance becomes the source again (#70).
- The admin bell names how an approval turned out (approved, declined, withdrawn, revoked).
- Notifications of the private category are deleted after 90 days instead of 180; switching the category off purges its caches (#63).
- Webhook payloads name the private category `private`, never `adult`; email and Discord carry no category name (#64).
- The member bundle is split by route; pages other than Discover load on first use.
- Adapters honour `X-RateLimit-*` headers and pause all callers until the window resets, at most 60 s (#75).
- The install guide covers building from source, the image tag scheme, reverse proxy exposure, volume ownership under rootless Docker and LXC, consistent backups, and that Starr logs in UTC (#95, #97).

### Fixed
- Focus returns to its opener after dialogs, the detail overlay and inline steps instead of dropping to the page; 44 px touch targets below 1024 px; no layout shift on load at 390 px; request rows wrap at 320 px (#74).
- Table selection has its own column; row dividers stay continuous; dialogs fit the viewport with a scrolling body (#88).
- A chunk that fails to load (offline, or gone after an update) no longer takes the page down.

### Security
- Every leak point of the private category is covered by tests: member API, admin views, audit entries, run reports, logs, image route, external notification channels; the private image cache logs no file paths and is served `no-store` (#56, #59, #63).
- Whisparr queue messages, which quote release names, leave the adapter only as a neutral hint (#58).
- Changing an admin's password ends their other sessions and pending logins; the current session cannot be revoked as "other" (#81).
- Private search text never appears in a URL; private ids still appear in paths, so keep `/api/v1/private` and `/api/v1/images/stashdb` out of reverse proxy access logs (see [`docs/configuration.md`](docs/configuration.md)) (#59).
- `?next=` after login only accepts relative in-app paths of the account's own area (#83).

### Known issues
- Music "Trending this week" can show the same album twice.
- Rolling back to 0.3.0 works on the 0.4.0 schema with limits: 0.3.0 does not show music requests, fails music acquisitions still pending and drops pending album stops (unmonitor those albums in Lidarr by hand), reports Navidrome as failed, and if it toggles the adult category the operator statement becomes invalid, so the private area stays closed until it is confirmed again (#52, #54, #56).

## 0.3.0 — 2026-11-03 · Phase 2: identity

Starr manages its members' accounts on Jellyfin and Emby: one password, the right libraries per category, suspend and delete in one place. Writes to media servers are off by default and go live per server only after an explicit, TOTP-protected confirmation.

### Added
- **Accounts overview**: Starr scans the accounts on every Jellyfin and Emby instance every 15 minutes, read-only, and marks admins as privileged (#38).
- **Libraries per category**: map each Jellyfin/Emby library to one category; unmapped libraries show up in "Needs you"; availability, "Open in" and removal detection only count a category's own libraries, so an adult title never counts as an available movie (#41).
- **Adoption and planner**: a members × servers matrix with suggested links to existing accounts, decisions per cell (create, link, none), invitations that name existing accounts, and a per-server plan of what Starr would change and why (#42).
- **Account writes with safe mode**: enable/disable accounts and set their libraries via read-modify-write of the full policy with read-back; plan-only by default per server, go live / pause / resume / approve with elevation; at most five destructive steps per server and hour, larger plans wait for approval (#44, #46).
- **Member passwords and My services**: the member's Starr password is handed sealed to the worker and set on their accounts; members activate their accounts or switch an existing one to the Starr password on "My services"; new accounts are created only together with a password (#45).
- **Lifecycle**: suspending a member disables their accounts; deleting a member deletes accounts Starr created after a 30-day grace period, adopted accounts are disabled and released, never deleted (#46).
- **Drift and conflicts**: changes made directly on a media server (admin rights gained, locked by the service, renamed, gone, stale library mappings) appear in "Needs you"; admins are notified about privileged and locked accounts (#46).
- **Removing requests**: members withdraw, admins revoke with a reason; Starr only stops monitoring and never deletes files (#37).
- **Catalog identity**: catalog keys per scheme and the categories music and adult prepared for phases 3 and 4 (#40).

### Security
- Linking accounts, going live and deleting members with accounts require re-entering the password; going live, resuming and approving require TOTP for every active admin, and disabling TOTP pauses all live servers (#44, #45, #46).
- Passwords never appear in logs, audit entries, job payloads, errors or API responses; only the Argon2 hash is stored, the hand-off is sealed for the worker and deleted after use or one hour (#45).
- A job retry never writes the same password twice, so devices are not logged out again (#46).

### Changed
- CI checks that the previous release image still serves on the new schema (rollback compatibility) (#39).

## 0.2.0 — 2026-11-02 · Phase 1: movies & series

Members discover, search and request movies and series; admins approve; Radarr/Sonarr acquire; members follow progress and open titles in Jellyfin or Emby.

### Added
- **Catalog**: TMDB adapter (trending, popular, upcoming, on your services, top rated, search, details with trailer) with relevance filters per category and an image proxy with disk cache; the browser never contacts TMDB (#19).
- **Categories**: catalog/source/watch-in roles per category, relevance settings with live Trending preview, quality profile, root folder and minimum availability per category; two secret classes (service credentials worker-only, catalog read tokens sealed with the web key) (#20).
- **Sources**: Radarr and Sonarr adapters (lookup, add, monitor seasons, queue progress, profiles/root folders, read-back after writes) (#17).
- **Watch in**: Jellyfin and Emby read adapters, inventory sync with completeness evidence, "Open in" deep links via each instance's public URL (#21).
- **Requests**: request lifecycle with approval or auto mode per member and category, shared acquisitions, withdraw, reject with reason, re-requests after a rejection always need approval, admin "Needs you" and request/acquisition overviews, submit and sync jobs (#23).
- **Member UI**: Discover swimlanes, search, detail sheet with season selection, Requests page (#24).
- **Follows**: follow a series and get new seasons requested in your name by a daily job (#26).
- **Notifications**: in-app bell for members and admins, email (SMTP) for members, webhook and Discord for admins, delivery with retries (#27, #32).
- **Writes paused** per Radarr/Sonarr instance: approvals are held until resumed, with a confirmation listing what will be sent (#28, #32).
- **Status journey card** behind every status chip: where a request stands and what comes next (#30).

### Fixed
- First run sends visitors to setup instead of the login form (#22).
- Write transactions take the write lock up front, so concurrent worker writes no longer fail with `SQLITE_BUSY_SNAPSHOT` (#25).
- Downloaded titles waiting for Jellyfin/Emby show "Importing" / "Almost ready" instead of "Downloading 100%", and the library is refreshed early (#29).

### Changed
- Release images build natively per platform (amd64, arm64) in about five minutes instead of two hours under emulation (#31).

## 0.1.0 — 2026-11-01 · Phase 0: foundation

First-run setup, admin and member accounts, invitations, sessions with TOTP, service instances with sealed credentials, job queue with runs, split mode (`starr web` / `starr worker`), Docker image.
