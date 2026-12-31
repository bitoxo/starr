---
title: Your own MusicBrainz mirror
description: When a MusicBrainz mirror is worth it, what it costs, and how Starr uses it.
---

With your own copy of MusicBrainz, searches, artist pages and album pages no longer wait for the public server. That server allows about one request per second for each IP address, and Starr keeps to it. An artist page or a search that isn't cached yet takes a few requests, so a member waits a second or more.

## When it pays

A mirror takes a strong machine and regular care, and Starr works well without one:

- **Try [Deezer as a second catalog](/music/#deezer-as-a-second-music-catalog) first.** It makes search and pages faster and costs nothing to run.
- **Set up a mirror** if you want speed without Deezer, or run one already for other programs.

MetaBrainz publishes the official setup as [musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker). Its README recommended this in December 2026; check it before you size a machine:

| | CPU threads | RAM | Disk |
| --- | --- | --- | --- |
| With search indexes | 16 | 16 GB | 350 GB |
| Without | 2 | 4 GB | 100 GB |

**Starr needs the search indexes.** Search, artist pages, genre lanes and the daily check of followed artists use them, and so does the search for [missing albums](/music-without-lidarr/#albums-musicbrainz-doesnt-have-yet).

## Connect it

1. Set up the mirror as its README describes, **with search indexes**.
2. Turn on replication, which keeps the database current, by default once a day. It needs an access token from MetaBrainz.
3. Rebuild the search indexes regularly, for example every week. Replication doesn't include them, and without this new albums show up late in Starr. The README calls live indexing not stable yet.
4. In Starr, open **Media stack → Services**, edit **MusicBrainz** and enter the address of the mirror as the **URL**, such as `http://192.168.1.10:5000`, without `/ws/2`. 5000 is the mirror's default port. Starr must be able to reach it from its container.

**You see** that the service is connected: Starr has read one artist from the mirror. There is nothing else to switch on.

To go back, enter `https://musicbrainz.org` again.

## How Starr treats it

- Every address whose host isn't `musicbrainz.org` or a subdomain of it counts as your mirror. Starr sends it up to 10 requests per second instead of one. [Two containers](/two-containers/) share that limit.
- If the mirror answers that it is busy (HTTP 503), Starr pauses for a moment, as with the public server.
- There is one MusicBrainz service: the mirror replaces the public server and doesn't stand beside it.

:::caution
Don't enter the IP address of `musicbrainz.org`, or a host name of yours that forwards to it. Starr would take it for a mirror and send more than the public server allows. MusicBrainz then declines all requests from your address until the rate drops.
:::

## What Starr contacts for music

A mirror replaces only MusicBrainz. The others stay public and keep their limits, so ListenBrainz and the Cover Art Archive become the slowest part.

- **MusicBrainz** (`musicbrainz.org`, or your mirror)
  - When somebody asks: search, albums, artists and labels, and songs unless Deezer finds them. Also the names of artists a member plays often, when the member has Starr look them up.
  - In the background: genre lanes, followed artists and labels. **From 0.17.0** also albums members noted as missing, and how many tracks an open album has, if you have music without Lidarr.
- **ListenBrainz** (`api.listenbrainz.org`, `labs.api.listenbrainz.org`): trending and popular albums, fresh releases, play counts, similar artists, and the order of genre lanes and album searches. It gets MusicBrainz IDs only, never the search text.
- **Cover Art Archive** (`coverartarchive.org`, `archive.org` and its storage hosts): album covers. Those of Discover's music lanes are also fetched ahead of time.
- **Deezer**, only if you add it (`api.deezer.com`, `cdn-images.dzcdn.net`)
  - When somebody asks: search, songs, albums, artists, album charts, covers and artist pictures.
  - In the background, **from 0.17.0**: the albums members noted from Deezer.
  - It gets search text and Deezer IDs, and picks the charts by the country of your server's IP address.

Members' browsers contact none of them: Starr fetches covers and pictures itself. Every request carries the User-Agent `Starr/<version> ( https://github.com/bitoxo/starr )`, and no login, no cookies and nothing about you or your members.

Everything else Starr contacts, for all categories, is listed in the [security policy](https://github.com/bitoxo/starr/blob/main/SECURITY.md#what-starr-connects-to).
