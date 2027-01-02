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
  <a href="https://github.com/bitoxo/starr/discussions">Discussions</a>
</p>

[![Discover in Starr: the trending film Spring as a full-width hero with a request button, and a row of film posters below](docs/images/discover.webp)](docs/images/discover.webp)

<p align="center">
  <a href="docs/images/detail.webp"><img alt="Detail view of the film Sintel with its poster, rating, description and a request button" src="docs/images/detail.webp" width="49%"></a>
  <a href="docs/images/inbox.webp"><img alt="Admin Inbox: suggestions for four albums to accept in one go, and three requests to approve" src="docs/images/inbox.webp" width="49%"></a>
</p>

<sub>Starr 0.17.0-beta.1 in a demo with placeholder data. Artwork: Blender Foundation and Blender Studio (CC BY), old film posters and paintings in the public domain; [sources and licences](docs/images/CREDITS.md).</sub>

## What it does

**For your members**

- Request movies and series (TMDB, to Radarr and Sonarr) and albums (MusicBrainz, to Lidarr or, from 0.17.0, without it), and podcasts (Apple's directory, to Audiobookshelf).
- Follow a series or an artist; new seasons and releases get requested in their name.
- Watch each request go from approval to "ready to watch", then open it in Jellyfin, Emby, Navidrome or Audiobookshelf, or in an app such as Infuse or Finamp (from 0.17.0).

**For you**

- One invite creates a member's accounts on Jellyfin, Emby, Navidrome and Audiobookshelf, with one password and the right libraries. Suspend or remove them in one place.
- Request quotas per category, with exceptions per member: over the quota a request waits for your approval instead of being refused, and members see their allowance before they ask.
- Accounts are plan-only until you go live: Starr shows what it would change on each media server and changes no account before you say so. Requests and the playlists of mixes don't wait for that: a request, once approved by you or automatically, goes straight to the service that gets it, such as Radarr.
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

From there to the first approved request, the **[docs](https://bitoxo.github.io/starr/)** say at each step what you should see.

<a id="good-to-know"></a><a id="coming-from-seerr"></a><a id="running-it"></a><a id="volume-ownership"></a><a id="build-from-source"></a><a id="reverse-proxy"></a><a id="hardened-setup"></a><a id="backups"></a><a id="updates"></a><a id="missing-albums"></a><a id="trailers"></a><a id="announcements"></a><a id="live-plays"></a><a id="mixes"></a><a id="sound-analysis"></a><a id="own-apps"></a><a id="supported-services"></a>

## Documentation

Everything else is at **[bitoxo.github.io/starr](https://bitoxo.github.io/starr/)**, with a search: installing Starr, the reverse proxy, backups, updates and rollback, connecting each service, and troubleshooting. There is a guide for your members too, and a comparison for those coming from Seerr.

Something wrong or missing there? [Tell me](https://github.com/bitoxo/starr/issues/new?template=bug_report.yml).

## FAQ

**Is it safe against my production servers?** That's what it's built for: Starr changes no account on a media server until you go live there, and never deletes media files. Approved requests and the playlists of mixes do go out before that. The [docs](https://bitoxo.github.io/starr/) list what Starr reads and writes, the limits, and what happens if you stop using it.

**Why no OIDC or SSO login?** Most of your people don't watch in a browser. Infuse, Swiftfin, the Emby apps and Subsonic clients log in to each server directly, and OIDC doesn't reach them. So every member gets one password, the same on every server.

**Does it phone home?** No telemetry, no update check, no analytics. [Every host Starr contacts](SECURITY.md#what-starr-connects-to) is listed; browsers only talk to Starr, unless you let trailers play in it (from 0.17.0).

**AI?** No generative AI, and nothing goes to AI services. The optional sound analysis uses a small neural network that runs on your server. Any AI beyond that will be opt-in, off by default, and work with a model you host yourself.

**API?** The OpenAPI description is at `/api/openapi.json`. With music without Lidarr, programs of yours can also get the wanted albums and report progress (experimental, from 0.17.0).

## Roadmap

New in 0.16.0: members **follow the artists they play most** in one go and keep an edition of a mix they like; admins can turn on a sound analysis. Earlier versions: [changelog](CHANGELOG.md) and [releases](https://github.com/bitoxo/starr/releases).

Next, in the order you vote for them: [audiobook requests](https://github.com/bitoxo/starr/issues/68) · more personal settings · kids accounts · your own logo and colours · a nerd corner with uptimes and read-only SQL · a second music metadata source · an iOS app · opt-in AI: requests from listening history, a monthly "new for you" letter.

No dates. Each idea is an issue with the `roadmap` label: [vote with 👍](https://github.com/bitoxo/starr/issues?q=is%3Aissue+is%3Aopen+label%3Aroadmap+sort%3Areactions-%2B1-desc), I sort by votes.

Plex is not planned. Creating and managing each member's accounts is core to Starr. Plex accounts belong to plex.tv, where Starr can't create them or set their password, only share libraries with accounts that already exist.

## How it's built

Claude Code writes the code. Every feature starts as a written spec, every structural choice as an architecture decision record, and work lands in small slices with tests first. Each slice is reviewed by a separate review agent and by a human, and passes the same checks as CI (run locally with `just ci`) before it merges, including a check that the previous release still runs on the new schema.

That catches a lot, not everything. No independent security review has happened yet; more eyes on the security-relevant parts are the most useful contribution.

## Contributing

Wanted: a **co-maintainer**, **adapter owners** who run Emby or Navidrome, **testers** for release candidates, **security reviewers**, later **translators**. Say hello in [Discussions](https://github.com/bitoxo/starr/discussions).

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
