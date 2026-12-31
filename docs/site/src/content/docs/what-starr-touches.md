---
title: What Starr touches
description: What Starr reads and writes in your services, after which approval, what it never deletes, and what leaves your house.
---

Starr holds keys to your services. This page says what it does with them, and what it leaves alone.

**In short:** once a service is connected, Starr reads. It adds titles only for approved requests. It changes accounts only after you let it, server by server. It never deletes a movie, series, album or episode, nor its files.

## Radarr, Sonarr and Lidarr

**Reads** quality profiles, root folders, the titles it handles and their downloads. In Lidarr also metadata profiles.

**Writes** as soon as a request is approved, by you or automatically if you set that up for a member:

- It adds the title with the profile and folder you chose, and starts a search. In Sonarr only the requested seasons are monitored, in Lidarr only the requested albums.
- If the title is already there, Starr turns on monitoring for what was requested and starts a search, unless the files are there too. Profile and folder stay as they are. Lidarr searches for no album of an artist that isn't monitored. Starr doesn't turn the artist on, because Lidarr could then load other albums of that artist too. The request fails, and the **Inbox** has it: turn the artist on in Lidarr, then submit it again.
- If nobody wants the title any more and it isn't there yet, Starr turns monitoring off, but only where it had turned it on itself. The title stays in the list, and a running download goes on.
- **From 0.17.0** Starr has Lidarr search again for albums it did not find, at growing intervals.

These writes are on from the start. To stop them, pause the service in the column **Writes** under **Media stack → Services**. Approved requests then wait until you resume.

**Never:** delete a title, a file or a download, or change your profiles and folders.

The optional [adult category](/private-category/) works the same way with Whisparr.

## Jellyfin, Emby, Navidrome and Audiobookshelf

**Reads** the libraries and the accounts: name, whether they are active or administrators, and which libraries they see. Once you choose a server for a category, Starr also reads the titles there: movies and series in all libraries, and music, podcasts and audiobooks if the server is chosen for them. Of Navidrome it also reads tracks and playlists, and the past plays of a member who imports them with their own login.

### Accounts: only after you go live

Every server starts as **Plan only**: under **Media stack → Accounts** you see what Starr would do, and it does none of it. **Go live** applies the plan you see and keeps the server in sync from then on. Every active admin needs two-step verification for that. [Accounts on your servers](/accounts/) shows how to decide, go live, approve and pause.

Once live, Starr

- creates an account when the member enters their password,
- sets that password on the servers,
- turns accounts on and off. Navidrome can't do that, so there Starr sets a random password instead,
- sets which libraries an account sees, and undoes changes somebody made to this on the server,
- turns off the accounts of members you suspend or delete. 30 days after you delete a member ([`STARR_MEMBER_DELETE_GRACE_DAYS`](/configuration/)), it deletes the accounts it created for them. Accounts that existed before and were linked stay turned off, but are never deleted. If the member never used Starr, a linked account stays as it is.

**Safeguards:**

- Starr never touches administrators, accounts you ignore, or accounts you haven't decided on yet. It never lifts a lock the server set after failed logins.
- It stops and asks for your approval when more than 5 accounts on one server would be turned off, deleted or lose libraries within an hour, and when its last complete run is more than an hour old.
- If a server lists its accounts incompletely, Starr changes nothing there.
- **From 0.17.0** Starr changes no account on a server that is [older than it supports](/services/#older-versions).
- **Pause writes** stops the changes on a live server. One that is already under way still finishes. Starr pauses by itself if an active admin has no two-step verification.

### Podcasts and playlists: without going live

Two things are written even while a server is **Plan only**. You can pause each of them: podcasts under **Media stack → Services**, playlists under **Media stack → Categories → Music → Mixes** (**from 0.17.0**, before that under Services). Once the server is live they follow its account writes. **From 0.17.0** Starr also has your music server scan its files, which writes nothing: see [below](#music-without-lidarr).

- **Podcasts in Audiobookshelf:** Starr adds an approved podcast, has its newest episode downloaded if there is none yet, and turns on automatic downloads. If nobody wants it any more, Starr turns these off, but only where it had turned them on itself. It never deletes a podcast or an episode.
- **Mixes in Navidrome:** for members who turned mixes on, Starr keeps private playlists in their own account. It deletes only playlists it made itself, and leaves one alone once the member has changed its name, its tracks or who can see it.

The [sound analysis](/plays-and-mixes/#sound-analysis) is off until you turn it on. It reads your audio files through Navidrome and changes none.

## Music without Lidarr

**From 0.17.0** you can have [music without Lidarr](/music-without-lidarr/). [Programs of your own](/own-service/) can get the open albums from Starr, each with a key you create; this part is experimental. A key opens only that service's albums and the reports about them, and nothing says who asked for an album.

**Starr starts scans on your music server** once an album's files are in place, and when you select **Check library** under **Media stack → Services**. In Navidrome that is a quick scan, in Jellyfin and Emby a scan of the music libraries for new and changed files. Starr changes no setting there. This is on from the start, also while the server is **Plan only**. To stop it, switch off [**Scan for new albums**](/music-without-lidarr/#scans-on-your-music-server) in the settings of the service. With Lidarr as the source, Starr starts no scans.

Starr itself never gets access to your music folder. Only its [sorter](/sorter/) does, if you run that extra container: it adds albums you or your programs delivered, and never changes, replaces or deletes music you have.

## What leaves your house

Starr has no telemetry and no update check. It contacts:

| Whom | What for | When |
| --- | --- | --- |
| TMDB | Movies, series, posters | You connected it |
| MusicBrainz or your mirror | Artists and albums | You connected it |
| ListenBrainz | Charts, play counts, similar artists; gets MusicBrainz IDs only | With MusicBrainz |
| Cover Art Archive, archive.org | Album covers | With MusicBrainz |
| Deezer | Search, charts, pictures | You connected it |
| Apple | Podcast search, charts, covers | You connected it |
| StashDB | Adult category | You connected it |
| Your mail server, Discord, webhooks | Notifications | You set them up |

- The catalogs get search words, the IDs of titles and, if a member lets Starr find the artists they play often, the names of those artists. They don't learn which member it is about. They see the IP address of your server.
- **[Notifications](/notifications/)** about requests contain the title and, for example, the reason of a rejection. Those to admins can also name the member. Titles from the adult category are never named.
- **Your members' browsers** talk only to Starr, which also passes on all images. **From 0.17.0** you can [let trailers play in Starr](/categories/#let-trailers-play-in-starr); the browser then contacts YouTube once somebody starts one. This is off by default. Links to other sites open only on a click.

Your services make their own connections. Radarr, for example, contacts your indexers, and Audiobookshelf the podcast feeds. Starr has no part in that.

[Security](https://github.com/bitoxo/starr/blob/main/SECURITY.md#what-starr-connects-to) lists every host by name.

## Where your data and keys are

Unless you moved the key files, everything is in the folder `config`:

- `starr.db` holds members, requests and settings. Passwords of members and admins are kept as hashes. When a member's password has to reach a server, or a member imports past plays with their Navidrome login, an encrypted copy waits there for the worker, at most one hour. Whoever can read this file can read the requests.
- API keys, the Navidrome login, the mail password and webhook addresses are in `starr.db` too, but encrypted. The key for them is `secret.key`; `web.key` protects the TMDB and StashDB keys and two-step verification.

So treat `config` and every [backup](/backups/) of it like a password. The full list is under [What Starr stores](https://github.com/bitoxo/starr/blob/main/SECURITY.md#what-starr-stores).

## If you remove a service, or Starr

When you remove a service under **Media stack → Services**, Starr forgets the connection and its key. Nothing changes in the service itself: titles, accounts and playlists stay. It also goes on looking for what Starr gave it. In Starr, requests still open there fail, and the members who made them usually get a message; **from 0.17.0** Starr says before how many there are. It also names the first titles that are no longer wanted but not switched off there yet. For music, [move the open albums first](/leaving-lidarr/).

The service also stays as it is if you stop using Starr. Then delete the API keys you made for it in your services.
