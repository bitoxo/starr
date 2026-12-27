---
title: Starr
description: What Starr is, who it is for, and where to start.
---

Starr is one front door for your media stack. Your people request movies, series, music and podcasts in one place. You manage who gets in, on every server, from the same screen.

You run it yourself: one container that sits next to the services you already have, such as Radarr, Sonarr, Lidarr, Jellyfin, Emby, Navidrome and Audiobookshelf.

## Who it is for

Starr fits if you run media servers for family or friends and want

- one page where they ask for things and see what became of their request,
- to approve requests yourself, or set how much each member may request,
- one invitation that creates a member's accounts on your servers, and one place to suspend or remove them. Starr only plans these changes until you let it write to a server.

It is not the right tool if you

- use Plex: Starr creates and manages accounts, and Plex accounts belong to plex.tv,
- look for something that downloads, indexes or streams: Starr leaves that to the services you connect, and never deletes media files,
- need software that has settled: Starr is younger than 1.0 and has one maintainer.

An optional category for adult content is off until you turn it on, and only members you allow can see it.

## Where to start

- **Try it.** The [quick start](/quick-start/) goes from an empty folder to the first approved request. You need Docker, Radarr and a free TMDB account.
- **Decide.** [What Starr touches](/what-starr-touches/) says what Starr reads, writes and never deletes. [Services and versions](/services/) lists what it works with.
- **Run it.** [Install with Docker](/install/), put a [reverse proxy](/reverse-proxy/) in front, make [backups](/backups/) and [update](/updates/). [Configuration](/configuration/) lists every environment variable with its default. If something is wrong, [Troubleshooting](/troubleshooting/) is sorted by what you see.
- **Add music.** [Music](/music/) goes from the first service to a member's first album.
- **Look after it.** [Categories](/categories/) says what you offer, [Members and requests](/members/) who may request it, and [Accounts on your servers](/accounts/) how Starr manages their accounts.
- **Use it.** Somebody sent you an invitation link? [Using Starr](/using-starr/) is written for you, from joining to your own app. There is nothing to install.
- **Ask or help.** Questions go to [Discussions](https://github.com/bitoxo/starr/discussions/categories/q-a), and [Contributing](https://github.com/bitoxo/starr/blob/main/CONTRIBUTING.md) says where help is wanted.

## Which release these pages describe

The latest one. Its number stands beside the logo on every page, and your own is under **System → About** in Starr.

- **From the next release** marks what is finished but not in a release yet. You don't have it, even on `latest`.
- **From 0.17.0**, or another number, marks what comes with that release. If yours is older, you don't have it. The number can stand here shortly before the release is out.

The changes of each release are in the [changelog](https://github.com/bitoxo/starr/blob/main/CHANGELOG.md).
