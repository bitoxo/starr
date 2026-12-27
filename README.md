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

<p align="center">
  <a href="https://bitoxo.github.io/starr/"><strong>Documentation</strong></a> ·
  <a href="https://bitoxo.github.io/starr/quick-start/">Quick start</a> ·
  <a href="https://bitoxo.github.io/starr/troubleshooting/">Troubleshooting</a> ·
  <a href="https://github.com/bitoxo/starr/discussions">Discussions</a>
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

1. Save this as `compose.yaml`, run `mkdir config && sudo chown 1000:1000 config`, and set `STARR_PUBLIC_URL` to the address you will open.
2. Run `docker compose up -d` and copy the one-time `SETUP TOKEN` from `docker logs starr`.
3. Open exactly that address and create the first admin. The Inbox then walks you through the rest.

The **[quick start in the docs](https://bitoxo.github.io/starr/quick-start/)** goes on from there to the first approved request, and says at each step what you should see.

## Documentation

**[bitoxo.github.io/starr](https://bitoxo.github.io/starr/)** has a search and these pages:

| Page | What it covers |
|---|---|
| [Quick start](https://bitoxo.github.io/starr/quick-start/) | From an empty folder to a member's first approved movie request |
| <a id="running-it"></a><a id="volume-ownership"></a><a id="build-from-source"></a>[Install with Docker](https://bitoxo.github.io/starr/install/) | Image tags, who must own `/config` (LXC and rootless too), building the image yourself |
| <a id="reverse-proxy"></a>[Reverse proxy and HTTPS](https://bitoxo.github.io/starr/reverse-proxy/) | nginx, Caddy, Traefik, large uploads, a LAN address beside the public one |
| <a id="hardened-setup"></a>[Web and worker as two containers](https://bitoxo.github.io/starr/two-containers/) | Keep your services' API keys away from the part that is open to the internet |
| <a id="backups"></a>[Backups and restore](https://bitoxo.github.io/starr/backups/) | What to back up, how to restore it, moving to another machine |
| <a id="updates"></a>[Updates and rollback](https://bitoxo.github.io/starr/updates/) | Updating, and going back one release or further |
| <a id="supported-services"></a>[Services and versions](https://bitoxo.github.io/starr/services/) | What Starr works with, from which version, and which key it needs |
| [What Starr touches](https://bitoxo.github.io/starr/what-starr-touches/) | What it reads and writes, what it never deletes, what leaves your house |
| [Troubleshooting](https://bitoxo.github.io/starr/troubleshooting/) | Sorted by what you see, from the first start to being locked out |
| [Configuration](https://bitoxo.github.io/starr/configuration/) | Every environment variable |

Something wrong or missing there? [Tell me](https://github.com/bitoxo/starr/issues/new?template=bug_report.yml).

## Good to know

These topics have no page in the docs yet.

<a id="own-apps"></a>

<details>
<summary><b>Open titles in your own app</b> (from 0.17.0)</summary>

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

<a id="trailers"></a>

<details>
<summary><b>Trailers in the detail view</b> (from 0.17.0)</summary>

"Trailer" on a movie or series is a link to YouTube. Turn on "Play trailers in the detail view" under Media stack → Categories → Movies or Series → Discover, and it plays right there, in YouTube's player. Off by default. Pages that were already open need a reload. If your reverse proxy sets a `Content-Security-Policy` of its own, it must allow `frame-src https://www.youtube-nocookie.com` too.

What it means:

- Nothing is loaded from YouTube before a member taps "Trailer". From then on their browser contacts YouTube and Google, which see the member's IP address and the address of your Starr.
- Starr uses YouTube's privacy-enhanced address (`www.youtube-nocookie.com`). By YouTube's description the view then isn't used to personalise what someone sees there. It does not mean that nothing is collected.
- Informing your members is up to you. While it is on, their profile has a short note under Preferences.
- [YouTube's rules](https://developers.google.com/youtube/terms/developer-policies) also ask that users agree before they use the player, and that every video is looked up for whether it is made for kids. Starr does neither.
- [YouTube's Terms of Service](https://www.youtube.com/t/terms) and [Google's Privacy Policy](https://policies.google.com/privacy) apply.

Some videos don't play on other sites, for example those with an age limit; the link to YouTube is beside the player. Starr picks the trailer in the language of your movie and series data, else an English one.

</details>

<a id="announcements"></a>

<details>
<summary><b>Announcements to members</b> (from 0.17.0)</summary>

Under People → Announcements an admin tells everybody, the members of some categories or picked members something: planned downtime, a new category, a house rule. It comes to their bell and stands on top of their pages until they close it or it ends (after 7 days unless you change that). It is plain text with one optional link, sent in the language you write it in, and kept for 180 days.

- **Email** is a choice per announcement and needs an email server under System → Notifications. Unlike every other kind, members get these emails unless they switch them off in their profile under Notifications; each email says so.
- **Taking back** removes an announcement from every page and bell and stops emails that still wait. Emails already sent stay sent, and an announcement cannot be changed: take it back and send it again as new.
- The private category cannot be chosen: an announcement to it would tell who uses it. Emails leave Starr, so write nothing private in them.

</details>

<a id="wishlist"></a>

<details>
<summary><b>Music without Lidarr</b> (from 0.17.0)</summary>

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

<a id="missing-albums"></a>

<details>
<summary><b>Albums MusicBrainz doesn't have yet</b> (from 0.17.0)</summary>

Music requests go by MusicBrainz IDs, so an album MusicBrainz doesn't have can't be requested. Members can note it instead: on the Deezer page of the album, on the artist's page ("An album is missing") or in a music search. Starr first shows similar albums that can be requested already, also of types your music settings hide.

A note orders nothing. Starr looks for the album at MusicBrainz daily for 30 days, then weekly, and requests it for everyone who misses it once it is there, by their usual mode and quota. It does so by itself only when the Deezer link or the barcode leads to exactly one album by the same artist. An album found by its title alone is a suggestion in the Inbox for you to confirm or refuse. The admin page "Missing albums" lists the notes: correct one, join two, close one, or paste the MusicBrainz link yourself. A note from a Deezer page holds only the album's Deezer ID; everything else is read live. Whoever noted an album also gets a link to add it to MusicBrainz, where only published music belongs.

</details>

<a id="live-plays"></a>

<details>
<summary><b>New plays from Navidrome</b></summary>

Members with music have a page "For you" with their listening profile: their hours by year, what they played most and when they listen, their artists over the years, forgotten favourites, what played on this day in earlier years, and albums they played often that the library doesn't have. Nobody else can open it in Starr.

**Following artists:** from this page, or at the end of an import, "Follow your artists" lists the artists a member plays most. They tick some, or take the top 25, the top 50 or all from five hours on. Starr asks MusicBrainz who the names are, only once the member opens that list; where a name fits several artists, the member picks one.

**New plays:** to let Navidrome send Starr what members play, point its ListenBrainz support at Starr, in Navidrome's environment:

```yaml
      - ND_LISTENBRAINZ_ENABLED=true
      - ND_LISTENBRAINZ_BASEURL=https://starr.example.com/listenbrainz/1/   # your Starr address
```

Restart Navidrome; it must be able to reach that address. Then each member who wants it turns on "New plays" in Starr and enters the token shown there in their personal settings in Navidrome, under ListenBrainz.

- Starr can't see Navidrome's setting; "Connected" on the member's page means the token was used.
- A play only comes if the member's music app reports it to Navidrome, which most apps call scrobbling. When none has come for two weeks, or none within three days of connecting, the page tells the member to check that setting (from 0.17.0).
- The address applies to the whole Navidrome: while it points at Starr, nobody's plays go to listenbrainz.org.
- Navidrome doesn't send songs without an artist tag.

**Past plays** don't need this setup: members import them on that page with their Navidrome login (from Navidrome 0.64). They can also download their whole history there as a JSON file, or delete it.

</details>

<a id="mixes"></a>

<details>
<summary><b>Mixes in Navidrome</b></summary>

Mixes are playlists Starr makes from what a member listened to, out of tracks your library has. Each has its own cover (from Navidrome 0.61) and renews by itself. A member with a history and an account on a connected Navidrome turns them on under "For you"; nobody gets any without that. They are played in the music app, not in Starr.

| Mix | What is in it | Renewed |
|---|---|---|
| "On repeat" | what the member keeps playing at the moment | every Monday |
| "Back then" | a month or a year of theirs | every Monday |
| "Your day" | what they like to hear at this time of day | four times a day |
| "Your mixes", up to five | one for each corner of their taste: artists they play in the same sessions, and share genres where your tracks are tagged | every day |
| "Already here, never heard" | songs in your library they have never played, by artists they play and others close to them | every Monday |
| "Around an artist" | an artist they play a lot, with about every fifth track, and the artists they play beside them in the same sessions | every Monday with another artist; each one's turn comes again only after the others' |
| "Wind down", "Party", "Sport" (from 0.17.0) | songs that fit by their sound, first those the member plays, at most half new to them; needs the [sound analysis](#sound-analysis) | every Monday |

With the [sound analysis](#sound-analysis), similar tracks follow each other more often in every mix (from 0.17.0).

**For members:** "For you" shows why each mix exists, and its own page why each track is in it. A menu at each track offers "Not this artist" (none of their mixes has that artist any more) and "That was a phase" (what they played of the artist so far no longer counts for the next mixes). "For you" lists both, to take back; history, insights and follows stay as they are. "Keep this edition" saves the present tracks and cover as a second private playlist, named after the mix and its day. Starr never changes or removes that one, also when mixes are turned off.

**For admins:** the playlists are private in the member's account. Other members don't see them; Navidrome's admins do. Once a member changes one, Starr leaves it alone for good. Starr uses the Navidrome login it already has; account writes need not be live for it. Once a member has mixes on that Navidrome, you can pause the playlists under Media stack → Categories → Music → Mixes (from 0.17.0), before that under Services; once account writes have been live there, pausing those holds the playlists too. Until you resume, none is written or deleted.

</details>

<a id="sound-analysis"></a>

<details>
<summary><b>Sound analysis</b></summary>

Starr can measure how the tracks of your music library sound: tempo, loudness, key, figures on the sound and how a small neural network hears it. With this it orders the tracks of [mixes](#mixes) so that similar ones follow each other more often, and picks the songs for "Wind down", "Party" and "Sport" (from 0.17.0).

It is off until you turn it on under Media stack → Categories → Music → Mixes (from 0.17.0), before that under Services. That needs a Navidrome that is connected and chosen for music.

- **It stays on your server.** Starr reads every track from Navidrome, normally once and one after the other, and measures it itself. The network ([MusiCNN](crates/starr-audio/model/README.md)) comes with Starr, so nothing is downloaded either. It keeps only figures and changes no file.
- **It works at night**, from 1 to 6 in the time zone of the browser you turn it on with unless you change the hours, at low priority. A large library can take several nights. Tracks that are added or change later follow by themselves. The page shows how far it is, about how many more nights it takes (from 0.17.0) and how many tracks can't be measured.
- **Mixes use it** (from 0.17.0) when they are next renewed, as far as their tracks are measured. "Wind down", "Party" and "Sport" come once half of the songs are measured, or 1,000 in a larger library. Starr goes only by the sound, so a song can be out of place.

</details>

<a id="coming-from-seerr"></a>

<details>
<summary><b>Coming from Seerr</b></summary>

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

## FAQ

**Is it safe against my production servers?** That's what it's built for: Starr changes no account on a media server until you go live there, and never deletes media files. Approved requests and the playlists of [mixes](#mixes) do go out before that. [What Starr touches](https://bitoxo.github.io/starr/what-starr-touches/) has the details, the limits, and what happens if you stop using it.

**Why no OIDC or SSO login?** Most of your people don't watch in a browser. Infuse, Swiftfin, the Emby apps and Subsonic clients log in to each server directly, and OIDC doesn't reach them. So every member gets one password, the same on every server.

**Does it phone home?** No telemetry, no update check, no analytics. [Every host Starr contacts](SECURITY.md#what-starr-connects-to) is listed; browsers only talk to Starr, unless you let [trailers](#trailers) play in it (from 0.17.0).

**AI?** No generative AI, and nothing goes to AI services. The optional [sound analysis](#sound-analysis) uses a small neural network that runs on your server. Any AI beyond that will be opt-in, off by default, and work with a model you host yourself.

**API?** The OpenAPI description is at `/api/openapi.json`. To connect a program to the wishlist (from 0.17.0), see [a service you run](docs/own-service.md).

In the docs: [locked out](https://bitoxo.github.io/starr/troubleshooting/#locked-out-as-admin) · [music pages are slow](https://bitoxo.github.io/starr/troubleshooting/#music-pages-are-slow) · [an album I have can still be requested](https://bitoxo.github.io/starr/troubleshooting/#an-album-i-have-can-still-be-requested)

## Roadmap

New in 0.16.0: members **follow the artists they play most** in one go and keep an edition of a [mix](#mixes) they like; admins can turn on a [sound analysis](#sound-analysis). Earlier versions: [changelog](CHANGELOG.md) and [releases](https://github.com/bitoxo/starr/releases).

Next, in the order you vote for them: [audiobook requests](https://github.com/bitoxo/starr/issues/68) · more personal settings · kids accounts · your own logo and colours · a nerd corner with uptimes and read-only SQL · a second music metadata source · an iOS app · opt-in AI: requests from listening history, a monthly "new for you" letter.

No dates. Each idea is an issue with the `roadmap` label: [vote with 👍](https://github.com/bitoxo/starr/issues?q=is%3Aissue+is%3Aopen+label%3Aroadmap+sort%3Areactions-%2B1-desc), I sort by votes.

Plex is not planned. Creating and managing each member's accounts is core to Starr. Plex accounts belong to plex.tv, where Starr can't create them or set their password, only share libraries with accounts that already exist.

## How it's built

One maintainer, with Claude Code writing the code. Every feature starts as a written spec, every structural choice as an architecture decision record, and work lands in small slices with tests first. Each slice is reviewed by a separate review agent and by me, and passes the same checks as CI (run locally with `just ci`) before it merges, including a check that the previous release still runs on the new schema.

That catches a lot, not everything. No independent security review has happened yet; more eyes on the security-relevant parts are the most useful contribution.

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
