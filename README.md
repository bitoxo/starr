<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/starr-mark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/starr-mark-on-light.svg">
    <img alt="Starr logo: star trails circling a gold star" src="docs/images/starr-mark-on-light.svg" width="88">
  </picture>
</p>

<h1 align="center">Starr</h1>

<p align="center">
  <strong>One front door for your media stack.</strong><br>
  Your people request movies, series, music and podcasts in one place.
  You manage who gets in, on every server, from the same screen.
</p>

<p align="center">
  <a href="https://github.com/bitoxo/starr/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/bitoxo/starr"></a>
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
  <a href="https://github.com/bitoxo/starr/pkgs/container/starr"><img alt="Container image on GHCR" src="https://img.shields.io/badge/image-ghcr.io%2Fbitoxo%2Fstarr-2b3137"></a>
  <img alt="Platforms: amd64, arm64" src="https://img.shields.io/badge/platforms-amd64%20%7C%20arm64-555">
</p>

> [!NOTE]
> Starr 0.16.0 is young and pre-1.0 (GPL-3.0-or-later): one maintainer, first commit in November 2026, running against my own production stack. 1.0 comes once it has run stably in real installs for a while.

![Discover in Starr: a full-width hero with this week's top 10, and rows of covers below](docs/images/discover.webp)

<details>
<summary>More screenshots</summary>

**Preview card.** Hover a cover for the essentials and the next step.

![Preview card of a movie over a row of covers, with rating, genres and a request button](docs/images/hover-card.webp)

**Detail overlay.** Everything about a title, and a request button that says what happens next.

![Detail overlay of a movie with its poster, tagline and the request button](docs/images/detail.webp)

**Albums.** From MusicBrainz, with the tracklist, sent to Lidarr or [kept on a wishlist](#wishlist) (from 0.17.0).

![Album overlay with tracklist and a request button](docs/images/album.webp)

**Admin inbox.** Approvals and anything that failed, in one list.

![Admin inbox with requests to approve and failed downloads to fix](docs/images/admin-inbox.webp)

**Accounts.** Who has which account on which server, and what Starr would do, before anything is written.

![Accounts matrix: members against Emby, Jellyfin and Navidrome with planned steps](docs/images/accounts.webp)

</details>

<sub>Member screenshots come from a real install, admin screenshots from a demo environment with fake services and placeholder data. Posters and artwork via TMDB and Cover Art Archive.</sub>

## What it does

**For your members**

- Request movies and series (TMDB, to Radarr and Sonarr) and albums (MusicBrainz, to Lidarr or, [without Lidarr](#wishlist), on a wishlist (from 0.17.0)).
- Follow a series or an artist; new seasons and releases get requested in their name.
- Watch each request go from approval to "ready to watch", then open it in Jellyfin, Emby or Navidrome, or in [your own app](#own-apps) (from 0.17.0).

**For you**

- One invite creates a member's accounts on Jellyfin, Emby and Navidrome, with one password and the right libraries. Suspend or remove them in one place.
- Request quotas per category, with exceptions per member: over the quota a request waits for your approval instead of being refused, and members see their allowance before they ask.
- Accounts are plan-only until you go live: Starr shows what it would change on each media server and changes no account before you say so. Requests and the playlists of [mixes](#mixes) don't wait for that: a request, once approved by you or automatically, goes straight to Radarr, Sonarr, Lidarr or whatever serves its category.
- API keys encrypted at rest, optional web/worker split so the internet-facing part can't read them, TOTP, audit log, no telemetry.
- One Rust binary with SQLite and the UI built in. Rolling back one release is changing the image tag. A fresh install idles at about 20 MB of RAM; the image is about 175 MB.

Starr sits on top of your stack: it doesn't download, index or stream, never deletes media files, and has no generative AI. Switch it off and everything keeps working as before. Optional and off by default: a private category for Whisparr and StashDB that only members you allow can see.

## Quick start

```yaml
services:
  starr:
    image: ghcr.io/bitoxo/starr:latest
    container_name: starr
    user: "1000:1000"          # owner of ./config on the host
    environment:
      - STARR_PUBLIC_URL=http://192.168.1.10:7979   # the address you open
    volumes:
      - ./config:/config       # a local disk, not a network share
    ports:
      - "7979:7979"
    restart: unless-stopped
```

1. `mkdir config && sudo chown 1000:1000 config`, and set `STARR_PUBLIC_URL` to the address you will open. Starr rejects changes sent from any other origin; list further addresses (say, a hostname next to the IP) in `STARR_ADDITIONAL_ORIGINS`.
2. `docker compose up -d`, then copy the one-time `SETUP TOKEN` from `docker logs starr`.
3. Open exactly the address in `STARR_PUBLIC_URL` and create the first admin. The admin inbox walks you through the rest: connect services (you need a free TMDB API read access token), switch on a category, turn on TOTP, invite members.

Before the first request:

- For each category, under Media stack → Categories, save the relevance once (Discover stays off until then) and choose a quality profile and root folder for its source (music also a metadata profile; podcasts a library and folder instead; the [wishlist](#wishlist) (from 0.17.0) none of them).
- Tick the category in the invitation; none is ticked by default.
- Only members can request, admins can't: invite yourself as a member too.

Images: `ghcr.io/bitoxo/starr:0.16.0`, `:0.16` or `:latest`. Every environment variable is in [configuration](docs/configuration.md).

## Running it

<details>
<summary><a id="hardened-setup"></a><b>Hardened setup: web and worker as two containers</b></summary>

Run the same image twice: `starr web` serves HTTP and only queues jobs, `starr worker` runs them and opens no port. They share `/config` and talk only through the database. Only the worker holds `secret.key`, which opens the stored service credentials; the web container seals new ones with the worker's public key and can never read them back. The web container holds `web.key` (admins' TOTP secrets, TMDB and StashDB read tokens); the worker gets it read-only.

The complete file is [`compose.split.example.yaml`](compose.split.example.yaml). To switch from a single container: stop it, move `config/secret.key` to `worker-key/` and `config/web.key` to `web-key/`, start both.

- Only one worker runs jobs at a time. A second one waits and takes over within about 15 seconds when the first stops, or a minute if it crashed.
- Both may start together; migrations and the pre-migration backup run once.
- Trade-off: a compromised web container gets the database, TOTP seeds and catalog tokens, but not the key to your services. The cost is a second container and a second key directory to back up.

Internet-facing with member accounts on your media servers? Use this setup: members type their password into the web container, which seals it for the worker.

</details>

<details>
<summary><a id="reverse-proxy"></a><b>Reverse proxy</b></summary>

Point the proxy at port 7979 and set `STARR_PUBLIC_URL` to the public https URL. Set `STARR_BEHIND_PROXY=true` only if Starr is reachable exclusively through the proxy: Starr then trusts one hop of `X-Forwarded-For` (login throttling) and `X-Forwarded-Proto` (`__Host-` `Secure` cookies on https), and only from a loopback or private peer address. From any other peer the headers are ignored.

Publish 7979 only to the proxy:

```yaml
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_BEHIND_PROXY=true
    ports:
      - "127.0.0.1:7979:7979"   # proxy on the host; drop `ports:` if it shares the Docker network
```

A proxy in the same Docker network needs no published port (point it at `starr:7979`). Docker's published ports bypass host firewalls such as ufw, so binding to an address beats a firewall rule. Rootless Docker and Docker's userland proxy can make every client look private; then only keeping 7979 closed protects you.

**TLS proxy in front and 7979 also open on the LAN** works, but costs something either way: with `false` cookies lack `Secure` and everyone behind the proxy shares one login-throttling address; with `true` anyone on the LAN can pick their own throttling address. Better: close 7979 to all but the proxy, set `true`, and send LAN users through the proxy too.

The image's health check runs inside the container and needs no published port. For outside monitoring use `https://starr.example.com/api/v1/health` (200, or 503 when the database doesn't answer).

**Uploads:** members can import their Spotify history as a file. The ZIP usually has a few dozen MB, its unpacked JSON files together several hundred; Starr accepts up to 1 GiB on `/api/v1/me/plays/import` and little everywhere else. nginx refuses more than 1 MB unless told otherwise:

```nginx
    location = /api/v1/me/plays/import {
        client_max_body_size 1g;
        proxy_request_buffering off;   # no second copy on the proxy's disk
        proxy_read_timeout 5m;         # Starr reads the file before it answers
        # proxy_pass and headers as in your location /
    }
```

Members can also download their history, up to several hundred MB. For nginx to pass on that a download broke off, it must speak HTTP/1.1 to Starr: put `proxy_http_version 1.1;` in your location `/`, if it isn't there. Otherwise a broken download may look finished, and only the incomplete JSON shows it.

Caddy and Traefik have no limit by default. Cloudflare's proxy allows 100 MB on its free plan: enough for the ZIP.

Using the private category? Keep its paths out of your proxy's access log ([how](docs/configuration.md#reverse-proxy-and-the-private-category)).

</details>

<details>
<summary><a id="volume-ownership"></a><b>Volume ownership</b></summary>

Starr runs as UID 1000 and needs to own `/config`. Create the directory before the first start, or Docker creates it as root and Starr can't write.

- **Plain Docker:** `sudo chown 1000:1000 config`.
- **Unprivileged LXC** (Proxmox, default mapping), bind-mounted from the host: the host directory belongs to `101000`.
- **Rootless Docker or user namespaces:** the start of your range in `/etc/subuid` plus 999.

`/config` must be on a local disk: SQLite needs working file locks.

</details>

<details>
<summary><a id="backups"></a><b>Backups and restore</b></summary>

Back up all of `/config`, above all **`starr.db` together with `secret.key` and `web.key`**. In the hardened setup the key files live in their own directories; back those up too. Restore `starr.db` without its `secret.key` and Starr asks for every service's API key again; without `web.key` it asks for the catalog tokens and refuses to start while admins have TOTP (restore the key, or `starr admin recover <user> --reset-totp`).

SQLite runs in WAL mode, so copying `starr.db` alone while Starr runs can give you a stale or broken copy. Consistent ways:

- a filesystem snapshot (ZFS, LVM, Btrfs, Proxmox) that takes `starr.db`, `-wal` and `-shm` at the same instant,
- stop the container, copy, start,
- SQLite's online backup, on the host or in another container (the image has no `sqlite3`), as the UID that owns `/config` (as root it can leave root-owned `-wal`/`-shm` files behind that lock Starr out):
  `sudo -u '#1000' sqlite3 config/starr.db ".backup 'backup/starr-$(date +%F).db'"`

To restore a `.backup` file: stop Starr, put it in place as `starr.db` owned by 1000 (or its mapped UID), delete any leftover `starr.db-wal` and `starr.db-shm`. The empty `starr.db.migrate.lock` holds no data; skip it.

</details>

<details>
<summary><a id="updates"></a><b>Updates and rollback</b></summary>

Pull and restart; migrations run at start-up. Before migrating, Starr copies the database to `/config/backups` (newest five kept, database only, no key files).

A release `vX.Y.Z` publishes `X.Y.Z`, `X.Y` and `latest`; a pre-release like `v0.6.0-rc.1` publishes only `0.6.0-rc.1`. Pin `:0.16.0` or `:0.16` to update by hand. The [changelog](CHANGELOG.md) lists what changed.

A release only adds to the schema; removals wait at least one release. CI starts the previous release on the new schema and checks it serves login, so rolling back one release is switching the tag back. Further back: restore from `/config/backups`.

</details>

<details>
<summary><a id="build-from-source"></a><b>Build from source</b></summary>

```sh
git clone https://github.com/bitoxo/starr.git && cd starr
git checkout v0.16.0              # a release tag; leave out to build main
docker build -t starr:0.16.0 .
```

Then use `image: starr:0.16.0`. Expect a few minutes and several GB of build cache (`docker builder prune`). A build from `main` reports the last release's version, so name the commit in bug reports.

</details>

## Good to know

<details>
<summary><a id="supported-services"></a><b>Supported services and versions</b></summary>

| Service | Role | Minimum version |
|---|---|---|
| Radarr | movie requests | 5.0 |
| Sonarr | series requests | 4.0.4 |
| Lidarr | album requests (optional: [music without Lidarr](#wishlist) (from 0.17.0)) | 3.0 |
| Whisparr | private category requests | 3.1.0.2088 (v3) |
| Jellyfin | availability, "Open in", accounts | 10.11 |
| Emby | availability, "Open in", accounts | 4.10 |
| Navidrome | availability, "Open in", accounts; [receiving a member's new plays](#live-plays), importing their past ones (from 0.64), keeping their [mixes](#mixes) as playlists | 0.58 |
| Audiobookshelf | podcast requests, podcast and audiobook libraries, accounts | 2.26 |
| TMDB, MusicBrainz, StashDB, Apple Podcasts directory | catalogs | |
| Deezer (public API, no account) | optional second music catalog on top of MusicBrainz, which music always needs (you set which catalog comes first; Deezer can also be the only catalog while MusicBrainz stays connected under Services): artists, albums and covers shown live, never stored; a "Charts" lane on Discover; a result MusicBrainz knows (by its Deezer link or barcode) opens as the MusicBrainz page and can be requested; private, non-commercial use under [Deezer's terms](https://developers.deezer.com/termsofuse) | |
| Email, Discord, webhooks | notifications; admins' [announcements](#announcements) by email (from 0.17.0) | |

Newer versions are accepted too, including releases Starr has not been tested with yet. Below the minimum Starr keeps reading but stops writing to that service, and says so under Services. Several Jellyfin and Emby instances work side by side.

</details>

<details>
<summary><a id="own-apps"></a><b>Open titles in your own app</b> (from 0.17.0)</summary>

"Open in" leads to the web page of your media server. If you watch or listen in an app, choose it under Profile → Preferences, or with "Use another app" beside "Open in". The choice belongs to the device you make it on, with one app for movies and series and one for music. "In the browser" stays beside the button.

| App | Runs on | Opens | Needs | Tried on a device |
|---|---|---|---|---|
| Infuse | iPhone, iPad, Mac | movies and series from Jellyfin or Emby | the title's TMDB ID; the server added to Infuse's library, not in direct mode | yes |
| Emby | iPhone, iPad | movies and series from Emby | | yes, on an iPhone |
| Emby | Android | movies and series from Emby | | not yet |
| Moonfin, Fladder | phone and computer | movies and series from Jellyfin | | not yet |
| Swiftfin | iPhone, iPad | movies and series from Jellyfin | your Jellyfin account linked to Starr, or created by it | not yet |
| Finamp | phone and computer | albums from Jellyfin | | not yet |
| Tempus | Android | albums from Navidrome | | not yet |

Starr offers only apps that work with your servers, and the server needs a public URL under Media stack → Services, as for every "Open in" link. Where an app can't open a title, the button leads to the web page. The app must be signed in to the same server. Starr can't tell whether an app is installed: on an iPhone or a computer the link then shows an error or does nothing, while browsers on Android should open the web page instead. No link starts playback or contains a password or token. The link for Swiftfin contains your user ID on the Jellyfin server; only you get it.

The official Jellyfin and Audiobookshelf apps, Symfonium and Arpeggi had no link to a title that we could find (December 2026).

</details>

<details>
<summary><a id="trailers"></a><b>Trailers in the detail view</b> (from 0.17.0)</summary>

"Trailer" on a movie or series is a link to YouTube. Turn on "Play trailers in the detail view" under Media stack → Categories → Movies or Series → Discover, and it plays right there, in YouTube's player. Off by default. Pages that were already open need a reload. If your reverse proxy sets a `Content-Security-Policy` of its own, it must allow `frame-src https://www.youtube-nocookie.com` too.

What it means:

- Nothing is loaded from YouTube before a member taps "Trailer". From then on their browser contacts YouTube and Google, which see the member's IP address and the address of your Starr.
- Starr uses YouTube's privacy-enhanced address (`www.youtube-nocookie.com`). By YouTube's description the view then isn't used to personalise what someone sees there. It does not mean that nothing is collected.
- Informing your members is up to you. While it is on, their profile has a short note under Preferences.
- [YouTube's rules](https://developers.google.com/youtube/terms/developer-policies) also ask that users agree before they use the player, and that every video is looked up for whether it is made for kids. Starr does neither.
- [YouTube's Terms of Service](https://www.youtube.com/t/terms) and [Google's Privacy Policy](https://policies.google.com/privacy) apply.

Some videos don't play on other sites, for example those with an age limit; the link to YouTube is beside the player. Starr picks the trailer in the language of your movie and series data, else an English one.

</details>

<details>
<summary><a id="announcements"></a><b>Announcements to members</b> (from 0.17.0)</summary>

Under People → Announcements an admin tells everybody, the members of some categories or picked members something: planned downtime, a new category, a house rule. It comes to their bell and stands on top of their pages until they close it or it ends (after 7 days unless you change that). It is plain text with one optional link, sent in the language you write it in, and kept for 180 days.

- **Email** is a choice per announcement and needs an email server under System → Notifications. Unlike every other kind, members get these emails unless they switch them off in their profile under Notifications; each email says so.
- **Taking back** removes an announcement from every page and bell and stops emails that still wait. Emails already sent stay sent, and an announcement cannot be changed: take it back and send it again as new.
- The private category cannot be chosen: an announcement to it would tell who uses it. Emails leave Starr, so write nothing private in them.

</details>

<details>
<summary><a id="wishlist"></a><b>Music without Lidarr</b> (from 0.17.0)</summary>

If you buy or rip your music yourself, use Starr's wishlist instead of Lidarr. Members request, and requests are approved, as with Lidarr; an approved album then stands on a list until your music server has it. Starr searches for nothing and downloads nothing: you add your own files.

1. Under Media stack → Services, add MusicBrainz and your music server (Navidrome, Jellyfin or Emby).
2. Under Media stack → Categories → Music, set MusicBrainz as the catalog and the music server under "Open in", and choose its music libraries if it asks for them.
3. There, under "Source", choose "Use the wishlist". No quality profile or folder is needed.

The admin page "Wishlist" then shows each album with its release date, who asked for it and a link to MusicBrainz. **Your files need MusicBrainz tags**, above all the release group ID: Starr recognises an album by it, not by its name. A tagger that uses MusicBrainz writes them. Once your music server has scanned the files, Starr's next library sync takes the album off the list and tells whoever asked for it. If only some tracks are there, it stays on the list as partly available.

**When Starr doesn't recognise an album** that is on your music server, its files usually have no MusicBrainz tags, or it is an edition with fewer tracks than MusicBrainz counts. Tag the files, or choose "Mark arrived" on the wishlist: the album then counts as available for good, and whoever asked for it is told. Under "By hand" you can put it back on the list as long as Starr doesn't recognise it.

"Export" saves the albums the page shows as a CSV or text file, or copies them. The names of members are not included.

You can switch between Lidarr and the wishlist at any time. Open requests stay with the source they started with; only new ones go to the other. To take the open ones along, choose "Move" under "Source" after switching. Starr first stops Lidarr from looking for them; albums that are loading there, already have files or are monitored there without Starr having switched it on stay with Lidarr. While the wishlist is in use, the last music server of the category can't be removed.

**A service you run** (experimental) can read the wishlist and report how far it is with each album, with a key from Media stack → Categories → Music: [how to connect one](docs/own-service.md). An album still arrives only when your music server has it.

</details>

<details>
<summary><a id="missing-albums"></a><b>Albums MusicBrainz doesn't have yet</b> (from 0.17.0)</summary>

Music requests go by MusicBrainz IDs, so an album MusicBrainz doesn't have can't be requested. Members can note it instead: on the Deezer page of the album, on the artist's page ("An album is missing") or in a music search. Starr first shows similar albums that can be requested already, also of types your music settings hide.

A note orders nothing. Starr looks for the album at MusicBrainz daily for 30 days, then weekly, and requests it for everyone who misses it once it is there, by their usual mode and quota. It does so by itself only when the Deezer link or the barcode leads to exactly one album by the same artist. An album found by its title alone is a suggestion in the Inbox for you to confirm or refuse. The admin page "Missing albums" lists the notes: correct one, join two, close one, or paste the MusicBrainz link yourself. A note from a Deezer page holds only the album's Deezer ID; everything else is read live. Whoever noted an album also gets a link to add it to MusicBrainz, where only published music belongs.

</details>

<details>
<summary><a id="live-plays"></a><b>New plays from Navidrome</b></summary>

Members with music have a page "For you" with their listening profile: their hours by year, what they played most and when they listen, their artists over the years, forgotten favourites, what played on this day in earlier years, and albums they played often that the library doesn't have. Nobody else can open it in Starr. From this page, or at the end of an import, "Follow your artists" lists the artists they play most: they tick some, or take the top 25, the top 50 or all from five hours on, and follow them in one go. Starr finds out who the names are by asking MusicBrainz for them, only once the member opens that page; where a name fits several artists, the member picks one. To let Navidrome send it what they play, point Navidrome's ListenBrainz support at Starr, in Navidrome's environment:

```yaml
      - ND_LISTENBRAINZ_ENABLED=true
      - ND_LISTENBRAINZ_BASEURL=https://starr.example.com/listenbrainz/1/   # your Starr address
```

Restart Navidrome; it must be able to reach that address. Then each member who wants it turns on "New plays" in Starr and enters the token shown there in their personal settings in Navidrome, under ListenBrainz. Starr can't see Navidrome's setting; "Connected" on the member's page means the token was used. A play only comes if the member's music app reports it to Navidrome, which most apps call scrobbling; when none has come for two weeks, or none within three days of connecting, the page tells the member to check that setting (from 0.17.0).

The address applies to the whole Navidrome: while it points at Starr, nobody's plays go to listenbrainz.org. Navidrome doesn't send songs without an artist tag. Past plays don't need this setup: members import them on that page with their Navidrome login (from Navidrome 0.64). They can also download their whole history there as a JSON file, or delete it.

</details>

<details>
<summary><a id="mixes"></a><b>Mixes in Navidrome</b></summary>

A member with a history and an account on a connected Navidrome can turn on mixes on the page "For you": playlists Starr makes from what they listened to, out of tracks your library has, each with its own cover, and renews by itself. There are "On repeat", "Back then", "Your day", "Your mixes" (up to five, one for each corner of the member's taste: artists they play in the same sessions, and share genres where your tracks are tagged; new every day), "Already here, never heard" (songs in your library they have never played, by artists they play and others close to them; a new selection every Monday), "Around an artist" (an artist they play a lot, with about every fifth track, and the artists they play beside them in the same sessions; another artist every Monday, each one's turn coming again only after the others') and "Wind down", "Party" and "Sport" (songs that fit by their sound, first those the member plays, at most half new to them; a new selection every Monday). These three (from 0.17.0) need the [sound analysis](#sound-analysis). Covers need Navidrome 0.61 or newer. Nobody gets any without turning them on. With the [sound analysis](#sound-analysis), similar tracks follow each other more often in every mix (from 0.17.0). "For you" shows each with its cover and why it exists, and on its own page why each of its tracks is in it. There, a menu at each track lets the member say "Not this artist" (none of their mixes has that artist any more) or "That was a phase" (what they played of the artist so far no longer counts for the next mixes); "For you" lists what they said, to take back. Their history, insights and follows stay as they are. They are played in the music app, not in Starr.

The playlists are private in the member's account. Other members don't see them; Navidrome's admins do. Once a member changes one, Starr leaves it alone for good. On the page of a mix, "Keep this edition" saves the tracks and cover it has at the moment as a second private playlist, named after the mix and its day; Starr never changes or removes that one, also when mixes are turned off. Starr uses the Navidrome login it already has; account writes need not be live for it. Once a member has mixes on that Navidrome, you can pause the playlists in the admin area under Media stack → Categories → Music → Mixes (from 0.17.0), before that under Services; once account writes have been live there, pausing those holds the playlists too. Until you resume, none is written or deleted.

</details>

<details>
<summary><a id="sound-analysis"></a><b>Sound analysis</b></summary>

Starr can measure how the tracks of your music library sound: tempo, loudness, key, figures on the sound and how a small neural network hears it. With this it orders the tracks of [mixes](#mixes) so that similar ones follow each other more often, and picks the songs for "Wind down", "Party" and "Sport" (from 0.17.0). It is off until you turn it on in the admin area under Media stack → Categories → Music → Mixes (from 0.17.0), before that under Services; that needs a Navidrome that is connected and chosen for music.

Starr then reads every track from Navidrome, normally once and one after the other, and measures it on your server; nothing leaves it. The network ([MusiCNN](crates/starr-audio/model/README.md)) comes with Starr, so nothing is downloaded either. It keeps only figures and changes no file. It works during the hours you set (1 to 6 at night in the time zone of the browser you turn it on with, unless you change them), at low priority, and goes on the next night until all tracks are measured, which can take several nights for a large library. Tracks that are added or change later follow by themselves. A mix takes it into account (from 0.17.0) when it is next renewed, as far as its tracks are measured. "Wind down", "Party" and "Sport" come once half of the songs are measured, or 1,000 in a larger library. Starr goes only by the sound, so a song can be out of place. The page shows how far it is, about how many more nights it takes (from 0.17.0) and how many tracks can't be measured.

</details>

<details>
<summary><a id="coming-from-seerr"></a><b>Coming from Seerr</b></summary>

Seerr (formerly Overseerr and Jellyseerr) is mature and does things Starr doesn't. You can run both side by side while you try Starr.

| | Seerr | Starr |
|---|---|---|
| Movies and series | yes | yes |
| Music (Lidarr or a wishlist (from 0.17.0), MusicBrainz) | no | yes |
| Private category (Whisparr v3) | no | opt-in |
| Media servers | Plex, Jellyfin or Emby, one at a time | Jellyfin and Emby (several each), Navidrome |
| Plex | yes | not planned ([why](#roadmap)) |
| Creates and manages media server accounts | no, imports existing users | yes |
| Follow a series or artist | no | yes |
| Several Radarr/Sonarr servers | yes: a default plus e.g. a 4K server, chosen per request | connect several; one per category takes requests, switchable, no choice per request |
| Request quotas | yes | yes: over the quota a request waits for approval instead of being refused |
| OIDC / SSO login | no | no ([why](#faq)) |
| Languages | many | English, German |
| Database | SQLite or PostgreSQL | SQLite |
| Licence, maturity | MIT, years, many contributors | GPL-3.0, new, one maintainer |

Seerr column from its README and docs as of November 2026; corrections welcome.

Switching: connect the Radarr and Sonarr you already use (Starr recognises what's there and never removes anything), connect Jellyfin or Emby and map libraries to categories, link existing accounts in plan-only mode, invite members, go live per server. Seerr's request history isn't imported; open requests need to be requested again. Members who want one password switch their existing account to it themselves under "My services".

</details>

<details>
<summary><a id="faq"></a><b>FAQ</b></summary>

**Is it safe against my production servers?** That's what it's built for. Account writes stay off per server until you go live, which needs a fresh login and TOTP for every active admin. Approved requests still go out meanwhile (podcasts to Audiobookshelf, the rest to Radarr, Sonarr and the like), and so do the playlists of [mixes](#mixes); to hold requests, pause the service under Services (for Audiobookshelf the switch "Podcasts"). Starr never touches administrator accounts, accounts you mark ignored, or accounts a server locked. More than five disables, library removals or deletions per server within an hour wait for your approval. While any active admin has no TOTP (a new admin, too), account writes pause on every live server. Removing a member disables their accounts at once; after 30 days (`STARR_MEMBER_DELETE_GRACE_DAYS`) accounts Starr created are deleted, linked ones released. Give Starr its own credential in each server (an API key; on Navidrome its own admin user) and keep your own admin account as the way in without it.

**Why no OIDC or SSO login?** Most of your people don't watch in a browser. Infuse, Swiftfin, the Emby apps and Subsonic clients log in to each server directly, and OIDC doesn't reach them. So every member gets one password, the same on every server.

**What if I stop using Starr?** Nothing breaks. Accounts, passwords and library access stay as they are, Radarr and Sonarr keep what they have. Remove Starr's API keys and you're done.

**Does it phone home?** No telemetry, no update check, no analytics. Starr talks to your services and the catalogs you use; browsers only talk to Starr, unless you let [trailers](#trailers) play in it (from 0.17.0). Full host list in [SECURITY.md](SECURITY.md#what-starr-connects-to).

**AI?** No generative AI, and nothing goes to AI services. The optional [sound analysis](#sound-analysis) uses a small neural network that runs on your server. Any AI beyond that will be opt-in, off by default, and work with a model you host yourself.

**Locked out?** `docker exec -it starr starr admin recover <username>` (split setup: `starr-web`) prints a set-password link valid for 7 days; the old password works until it's used. `--reset-totp` also turns TOTP off and ends all sessions; `--create` with a new name makes a fresh admin (removed admins stay removed). Every recovery lands in the audit log.

**Music pages are slow.** The public MusicBrainz server allows about one request per second, and Starr keeps to it, so an artist page or search nobody opened before takes a second or two (repeat visits and the Discover lanes come from Starr's cache). With your own MusicBrainz mirror Starr lifts that limit: [Faster music with your own MusicBrainz mirror](docs/musicbrainz-mirror.md), which also lists every service Starr contacts for music. For faster music without a mirror, add Deezer under Services and as a second music catalog under Media stack → Categories → Music, and make it priority 1 there: search and album and artist pages then ask Deezer's public API (no account) first and MusicBrainz when Deezer fails; labels, genre lanes and requests still come from MusicBrainz. With MusicBrainz as priority 1 it is the other way round: Deezer steps in while MusicBrainz is overloaded or unreachable, for albums and artists Starr has mapped to Deezer before. Songs are searched on Deezer either way: it finds a song by its title alone, while MusicBrainz needs title and artist together. A Deezer album or artist opens as the MusicBrainz one when MusicBrainz knows it (by the Deezer link or the album's barcode, never by name), and can be requested there; one MusicBrainz doesn't know yet says so and links to adding it. Deezer can also be the only music catalog: requests and artist follows then read MusicBrainz by lookups only, and there are no labels, genre lanes or "Show all"; Discover's music then shows Deezer's charts only. Music always needs a MusicBrainz service under Services, the public server or your mirror, catalog of music or not: requests and follows go by MusicBrainz IDs, with Lidarr or the wishlist (from 0.17.0), and Starr asks MusicBrainz through no other path. Without one, music isn't ready and Media stack → Categories → Music says why.

**An album I have looks requestable.** Music availability matches by MusicBrainz ID. Untagged albums aren't recognised; Lidarr with "Write Audio Tags" tags them. For your own files see [Music without Lidarr](#wishlist) (from 0.17.0).

**API?** The OpenAPI description is at `/api/openapi.json`.

**Related to golift's `starr` Go library?** No. Same word, different projects.

</details>

<details>
<summary><a id="roadmap"></a><b>Roadmap</b>: what you vote for</summary>

New in 0.16.0: members **follow the artists they play most** in one go and keep an edition of a [mix](#mixes) they like; admins can turn on a [sound analysis](#sound-analysis). Earlier versions: [changelog](CHANGELOG.md) and [releases](https://github.com/bitoxo/starr/releases).

Next, in the order you vote for them: [audiobook requests](https://github.com/bitoxo/starr/issues/68) · more personal settings · kids accounts · your own logo and colours · a nerd corner with uptimes and read-only SQL · a second music metadata source · an iOS app · opt-in AI: requests from listening history, a monthly "new for you" letter.

No dates. Each idea is an issue with the `roadmap` label: [vote with 👍](https://github.com/bitoxo/starr/issues?q=is%3Aissue+is%3Aopen+label%3Aroadmap+sort%3Areactions-%2B1-desc), I sort by votes.

Plex is not planned. Creating and managing each member's accounts is core to Starr. Plex accounts belong to plex.tv, where Starr can't create them or set their password, only share libraries with accounts that already exist.

</details>

<details>
<summary><a id="how-its-built"></a><b>How it's built</b></summary>

One maintainer, with Claude Code writing the code. Every feature starts as a written spec, every structural choice as an architecture decision record, and work lands in small slices with tests first. Each slice is reviewed by a separate review agent and by me, and passes the same checks as CI (run locally with `just ci`) before it merges, including a check that the previous release still runs on the new schema.

That catches a lot, not everything. No independent security review has happened yet; more eyes on the security-relevant parts are the most useful contribution.

</details>

## Contributing

Starr has one maintainer, which is a risk for you and a limit for the project. Wanted: a **co-maintainer**, **adapter owners** who run Emby or Navidrome, **testers** for release candidates, **security reviewers**, later **translators**. Say hello in [Discussions](https://github.com/bitoxo/starr/discussions).

Ideas go to a [feature request](https://github.com/bitoxo/starr/issues/new?template=feature_request.yml); bugs, questions, security and how code gets in: [CONTRIBUTING.md](CONTRIBUTING.md).

References for contributors: verified facts about the services Starr talks to in [docs/concept/capabilities.md](docs/concept/capabilities.md), the visual design system in [docs/design/](docs/design/README.md).

<details>
<summary><b>Development setup</b></summary>

Rust (via rustup), Node 24 with pnpm, [just](https://github.com/casey/just) and sqlx-cli.

```sh
just web-install
just dev      # server on :7979, UI with hot reload on :5173
just check    # what CI checks
```

On a pull request GitHub Actions runs only the jobs its files need (`scripts/ci-areas.sh`), and none again when a push after a green run changes only text.

`just gen-api` regenerates the TypeScript API types after an API change, `just migration <name>` adds a migration (committed ones never change). Crates: `starr-core` (domain, no IO), `starr-db` (SQLite, migrations), `starr-worker` (jobs), `starr-mix` (personal playlists, no IO), `starr-audio` (sound analysis, run as a child process), `starr-server` (binary, API, embedded UI), `starr-secrets`, `starr-adapter-kit` and one crate per service in `crates/adapters/`. The UI in `web/` is React, TypeScript, Vite and Tailwind.

</details>

## License

[GPL-3.0-or-later](LICENSE), like Sonarr and Radarr. Not affiliated with the Servarr team, Seerr, or golift's `starr` library. This product uses the TMDB API but is not endorsed or certified by TMDB. The typeface on the covers of mixes is [Bricolage Grotesque](crates/starr-worker/assets/bricolage-grotesque/OFL.txt), under the SIL Open Font License 1.1. The sound analysis uses [MusiCNN](crates/starr-audio/model/README.md) by the Music Technology Group, Universitat Pompeu Fabra, under the [ISC licence](crates/starr-audio/model/LICENSE.md). If Starr is useful to you, you can [buy me a coffee](https://buymeacoffee.com/bitoxo).
