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

**Albums.** From MusicBrainz, with the tracklist, sent to Lidarr or [kept on a wishlist](https://bitoxo.github.io/starr/music-without-lidarr/) (from 0.17.0).

![Album overlay with tracklist and a request button](docs/images/album.webp)

**Admin inbox.** Approvals and anything that failed, in one list.

![Admin inbox with requests to approve and failed downloads to fix](docs/images/admin-inbox.webp)

**Accounts.** Who has which account on which server, and what Starr would do, before anything is written.

![Accounts matrix: members against Emby, Jellyfin and Navidrome with planned steps](docs/images/accounts.webp)

</details>

<sub>Member screenshots come from a real install, admin screenshots from a demo environment with fake services and placeholder data. Posters and artwork via TMDB and Cover Art Archive.</sub>

## What it does

**For your members**

- Request movies and series (TMDB, to Radarr and Sonarr) and albums (MusicBrainz, to Lidarr or, [without Lidarr](https://bitoxo.github.io/starr/music-without-lidarr/), on a wishlist (from 0.17.0)).
- Follow a series or an artist; new seasons and releases get requested in their name.
- Watch each request go from approval to "ready to watch", then open it in Jellyfin, Emby or Navidrome, or in [your own app](https://bitoxo.github.io/starr/using-starr/#open-titles-in-your-own-app) (from 0.17.0).

**For you**

- One invite creates a member's accounts on Jellyfin, Emby and Navidrome, with one password and the right libraries. Suspend or remove them in one place.
- Request quotas per category, with exceptions per member: over the quota a request waits for your approval instead of being refused, and members see their allowance before they ask.
- Accounts are plan-only until you go live: Starr shows what it would change on each media server and changes no account before you say so. Requests and the playlists of [mixes](https://bitoxo.github.io/starr/plays-and-mixes/#mixes-on-navidrome) don't wait for that: a request, once approved by you or automatically, goes straight to Radarr, Sonarr, Lidarr or whatever serves its category.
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
| [Music](https://bitoxo.github.io/starr/music/) | MusicBrainz, Lidarr, your music server and Deezer, up to a member's first album |
| <a id="wishlist"></a><a id="missing-albums"></a>[Music without Lidarr](https://bitoxo.github.io/starr/music-without-lidarr/) | The wishlist for files you add yourself, and albums MusicBrainz doesn't have yet (from 0.17.0) |
| [Your own MusicBrainz mirror](https://bitoxo.github.io/starr/musicbrainz-mirror/) | When it is worth it, what it costs, how to connect it |
| <a id="trailers"></a>[Categories](https://bitoxo.github.io/starr/categories/) | What you offer your members, why Discover or requests stay closed, and [trailers in Starr](https://bitoxo.github.io/starr/categories/#let-trailers-play-in-starr) (from 0.17.0) |
| [Members and requests](https://bitoxo.github.io/starr/members/) | Invitations, quotas, the Inbox, suspending and deleting |
| [Accounts on your servers](https://bitoxo.github.io/starr/accounts/) | Deciding who gets which account, going live, holding, pausing, what each server can do |
| <a id="live-plays"></a><a id="mixes"></a><a id="sound-analysis"></a>[Plays, mixes and sound analysis](https://bitoxo.github.io/starr/plays-and-mixes/) | Plays from Navidrome, playlists made from them, what you can see of it, and measuring how your music sounds |
| <a id="own-apps"></a>[Using Starr](https://bitoxo.github.io/starr/using-starr/) | For your members: joining, requesting, following, and opening titles in their own app (from 0.17.0) |
| [Your listening and mixes](https://bitoxo.github.io/starr/your-listening/) | For your members: importing past plays, and what each mix is |
| <a id="supported-services"></a>[Services and versions](https://bitoxo.github.io/starr/services/) | What Starr works with, from which version, and which key it needs |
| [What Starr touches](https://bitoxo.github.io/starr/what-starr-touches/) | What it reads and writes, what it never deletes, what leaves your house |
| [Connect a service you run](https://bitoxo.github.io/starr/own-service/) | A program of yours reads the wishlist and reports progress (experimental, from 0.17.0) |
| [Troubleshooting](https://bitoxo.github.io/starr/troubleshooting/) | Sorted by what you see, from the first start to being locked out |
| [Configuration](https://bitoxo.github.io/starr/configuration/) | Every environment variable |

Something wrong or missing there? [Tell me](https://github.com/bitoxo/starr/issues/new?template=bug_report.yml).

## Good to know

These topics have no page in the docs yet.

<a id="announcements"></a>

<details>
<summary><b>Announcements to members</b> (from 0.17.0)</summary>

Under People → Announcements an admin tells everybody, the members of some categories or picked members something: planned downtime, a new category, a house rule. It comes to their bell and stands on top of their pages until they close it or it ends (after 7 days unless you change that). It is plain text with one optional link, sent in the language you write it in, and kept for 180 days.

- **Email** is a choice per announcement and needs an email server under System → Notifications. Unlike every other kind, members get these emails unless they switch them off in their profile under Notifications; each email says so.
- **Taking back** removes an announcement from every page and bell and stops emails that still wait. Emails already sent stay sent, and an announcement cannot be changed: take it back and send it again as new.
- The private category cannot be chosen: an announcement to it would tell who uses it. Emails leave Starr, so write nothing private in them.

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

Switching: connect the Radarr and Sonarr you already use (Starr recognises what's there and never removes anything), connect Jellyfin or Emby and map libraries to categories, link existing accounts in plan-only mode, invite members, [go live per server](https://bitoxo.github.io/starr/accounts/#go-live). Seerr's request history isn't imported; open requests need to be requested again. Members who want one password switch their existing account to it themselves under "My services".

</details>

## FAQ

**Is it safe against my production servers?** That's what it's built for: Starr changes no account on a media server until you go live there, and never deletes media files. Approved requests and the playlists of [mixes](https://bitoxo.github.io/starr/plays-and-mixes/#mixes-on-navidrome) do go out before that. [What Starr touches](https://bitoxo.github.io/starr/what-starr-touches/) has the details, the limits, and what happens if you stop using it.

**Why no OIDC or SSO login?** Most of your people don't watch in a browser. Infuse, Swiftfin, the Emby apps and Subsonic clients log in to each server directly, and OIDC doesn't reach them. So every member gets one password, the same on every server.

**Does it phone home?** No telemetry, no update check, no analytics. [Every host Starr contacts](SECURITY.md#what-starr-connects-to) is listed; browsers only talk to Starr, unless you let [trailers](https://bitoxo.github.io/starr/categories/#let-trailers-play-in-starr) play in it (from 0.17.0).

**AI?** No generative AI, and nothing goes to AI services. The optional [sound analysis](https://bitoxo.github.io/starr/plays-and-mixes/#sound-analysis) uses a small neural network that runs on your server. Any AI beyond that will be opt-in, off by default, and work with a model you host yourself.

**API?** The OpenAPI description is at `/api/openapi.json`. To connect a program to the wishlist (from 0.17.0), see [a service you run](https://bitoxo.github.io/starr/own-service/).

In the docs: [locked out](https://bitoxo.github.io/starr/troubleshooting/#locked-out-as-admin) · [music pages are slow](https://bitoxo.github.io/starr/troubleshooting/#music-pages-are-slow) · [an album I have can still be requested](https://bitoxo.github.io/starr/troubleshooting/#an-album-i-have-can-still-be-requested)

## Roadmap

New in 0.16.0: members **follow the artists they play most** in one go and keep an edition of a [mix](https://bitoxo.github.io/starr/plays-and-mixes/#mixes-on-navidrome) they like; admins can turn on a [sound analysis](https://bitoxo.github.io/starr/plays-and-mixes/#sound-analysis). Earlier versions: [changelog](CHANGELOG.md) and [releases](https://github.com/bitoxo/starr/releases).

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
