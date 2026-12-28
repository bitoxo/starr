---
title: Services and versions
description: What Starr works with, from which version, what each service is for, and what its key must be allowed to do.
---

This page says which services Starr supports, which ones a category needs, and what to enter when you connect one under **Media stack → Services**. What Starr then does there is on [What Starr touches](/what-starr-touches/).

## Supported services

| Service | What it is for | From version |
| --- | --- | --- |
| Radarr | Gets requested movies | 5.0 |
| Sonarr | Gets requested series | 4.0.4 |
| Lidarr | Gets requested albums | 3.0 |
| Jellyfin | Movies, series and music: what is there, and members' accounts | 10.11 |
| Emby | Movies, series and music: what is there, and members' accounts | 4.10 |
| Navidrome | Music: what is there, members' accounts, playlists of mixes | 0.58 |
| Audiobookshelf | Podcasts and audiobooks: what is there, and members' accounts. Also gets requested podcasts | 2.26 |
| TMDB | Titles and posters of movies and series | any |
| MusicBrainz | Artists and albums | any |
| Deezer | A second music catalog, optional | any |
| Apple Podcasts directory | Finds podcasts | any |
| Whisparr | Optional adult category | 3.1.0.2088 |
| StashDB | Optional adult category | 0.10 |

"Any" stands for public services on the internet: there is no version for you to choose.

Notifications can go out by email, to Discord or to a webhook. You set these up under **System → Notifications**, not under Services: see [Notifications and announcements](/notifications/).

Some functions need more than the minimum:

- **Navidrome 0.61** for the covers of mixes, and **0.64** for members who import their past plays from it. See [Plays, mixes and sound analysis](/plays-and-mixes/).
- **Audiobookshelf 2.38.0** is what you should run. Older versions work, but Starr asks you to update, because 2.38.0 fixes access-control bugs.

### Newer versions

There is no upper limit. Starr accepts every newer version, also one it has never been tested with, and doesn't warn you about it.

### Older versions

The service gets the status **Needs attention** and the message "This version is older than Starr supports. Starr stays read-only."

- **Requests:** Starr adds nothing to a source that is too old. An approved request fails and appears in the **Inbox**. Update the service, then select **Submit again**.
- **Accounts:** **From 0.17.0** Starr changes no account and writes no password on a server that is too old, and goes on by itself after the update. If more than an hour has passed, and account changes are still due, everything there waits for your approval first, under **Media stack → Accounts**. A password a member entered waits up to an hour. After that, **My services** asks them for it again once the server is updated.

  Up to 0.16.0 that is true for Audiobookshelf only. On Jellyfin, Emby and Navidrome, Starr goes on writing accounts in spite of the message if you let it write them before. Pause these writes under **Media stack → Accounts** until the server is updated.

### When Starr checks

Starr checks address, key and version when you add or change a service, and when you select **Check now**. **From 0.17.0** it also checks every service every 15 minutes and after each start.

## What each category needs

| Category | Titles come from | Requests go to |
| --- | --- | --- |
| Movies | TMDB | Radarr |
| Series | TMDB | Sonarr |
| Music | MusicBrainz, Deezer | Lidarr |
| Podcasts | Apple Podcasts directory | Audiobookshelf |

- Members can request once the category is on and allowed for them, has a catalog and a source, and you chose the source's profile and folder (for Lidarr also a metadata profile, for podcasts a library and a folder). A media server is optional: with one, Starr also shows what is already there.
- There is a guide for each: [Movies and series](/movies-and-series/), [Music](/music/) and [Podcasts](/podcasts/).
- **Music always needs MusicBrainz**, the public server or your own mirror, even if members search in Deezer. Requests and followed artists go by MusicBrainz IDs. Without it, the page of the category says "Music isn't ready".
- **From 0.17.0** music works without Lidarr: approved albums then stand on a [wishlist](/music-without-lidarr/) until your music server has them. For this, a music server is required. Starr has it [scan for new albums](/music-without-lidarr/#scans-on-your-music-server); you can switch that off in the settings of the service.
- Audiobooks can't be requested. Members don't see them in Starr either; it manages [who sees which of these libraries](/podcasts/#audiobooks).
- You can connect several servers of the same kind. Only MusicBrainz, Deezer, the Apple Podcasts directory and StashDB exist once.

The adult category is off by default. It uses Whisparr 3 (version 2 is not supported) and StashDB, needs a statement from you as the operator, and you allow it member by member. See [Private category](/private-category/).

## Deezer as a second music catalog

Optional: Deezer makes search and artist pages faster and adds album charts to Discover. [The music guide](/music/#deezer-as-a-second-music-catalog) says how to add it, which of the two catalogs answers when, and under which terms you may use it.

## Address and key

**The URL** is the address at which Starr itself reaches the service, such as `http://192.168.1.10:7878`. If the service runs under a path, add it: `http://192.168.1.10:7878/radarr`. `localhost` doesn't work from inside a container.

**The public URL** is optional and exists for media servers only. It is the address your members open. Without it they get no "Open in" link.

Where you can, give Starr a key or user of its own, and keep your own admin account on each server. You can then take Starr's access away without losing yours.

If you move a service to another host, port or scheme, enter its key again. Starr checks the new details first and keeps the old ones if the check fails.

### Radarr, Sonarr, Lidarr, Whisparr

The API key from **Settings → General**, section **Security**. Usual ports are 7878, 8989, 8686 and 6969.

### Jellyfin and Emby

An API key made for Starr. In Jellyfin: **Dashboard → API Keys**, under **Advanced**. In Emby: the server dashboard, also under **Advanced**. The usual port of both is 8096.

### Navidrome

Navidrome has no API keys. Starr signs in with a username and password, and the user must be an administrator. Create one just for Starr. The usual port is 4533.

### Audiobookshelf

1. Create a user of type **Admin** for Starr, not root. Give it access to all libraries, all tags and explicit content.
2. Create an active API key for this user. Audiobookshelf shows it only once.

With fewer rights Starr doesn't see everything, and then changes nothing there.

### TMDB

The **API Read Access Token** from the API page of a free account. It is the long one, not the short API key.

### MusicBrainz, Deezer, Apple Podcasts directory

No key and no account; the address is filled in. For Deezer you accept its terms: private, non-commercial use only. For a MusicBrainz mirror of your own, see [the mirror guide](/musicbrainz-mirror/).

### StashDB

Your own API key, from an account that can only read and vote. Starr refuses a key that can do more.
