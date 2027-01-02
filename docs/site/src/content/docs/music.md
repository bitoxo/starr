---
title: Music
description: Set up music in Starr, from MusicBrainz, Lidarr and your music server to a member's first album.
---

This page takes you from a running Starr without music to the first album a member requested. Members request albums, never a whole artist, and Lidarr gets exactly those.

If you buy or rip your music yourself, follow [Music without Lidarr](/music-without-lidarr/) instead. It takes two steps from here.

## What you need

- **Lidarr** 3.0 or later, with an indexer, a download client and a root folder set up.
- **A music server** whose library covers that folder: Navidrome, Jellyfin or Emby. Starr runs without one, but then it can't show what is already there, and members get no "Open in" link.
- **MusicBrainz** needs no account and no key. Every request goes by its IDs.

[Services and versions](/services/#address-and-key) says where to find each key and which address to enter.

## Set it up

### 1. Connect MusicBrainz

Under **Services**, select **Add service**, choose **MusicBrainz** and select **Connect and check**. The address is filled in.

**You see** "MusicBrainz is connected". Select **Done**.

### 2. Connect Lidarr

Add **Lidarr** the same way, with its address and API key.

**You see** "Lidarr is connected". Starr sends nothing there yet.

### 3. Connect your music server

1. Add **Navidrome**, **Jellyfin** or **Emby**. Fill in the **Public URL** too: your members open albums there.
2. Select **Go to libraries**. If Starr asks for the categories, choose those the server is for, **Music** among them. Then select **Read libraries**.
3. Assign your music libraries to **Music** and select **Save libraries**.

**You see** that the server is set up. Starr has created no accounts there; you decide about that under **People → Accounts**.

### 4. Turn on music

1. Open **Settings → Music** and turn on **Offer Music to members**.
2. Open **Catalogs and music servers**. Under **Catalog**, choose MusicBrainz and select **Add**.
3. Under **Who brings the albums?**, choose Lidarr and select **Add**.
4. Open **Discover** and select **Save and turn on Discover**. Albums and EPs are chosen; search finds the other types too.

Up to 0.16.0 you find these in the tabs **Services** and **Discover**.

**You see** "Discover ready" and "Requests closed" at the top.

### 5. Open requests

Under **Which quality?** (up to 0.16.0 the tab **Source**), choose what Starr gives Lidarr with every album, then select **Save source settings**:

- **Quality profile**: what Lidarr looks for.
- **Metadata profile**: which release types Lidarr keeps for an artist. Take one that allows albums, EPs and studio releases. With a narrower one Lidarr may remove a requested album again, and Starr warns you.
- **Root folder**: where the albums go.

**You see** "Requests closed" disappear.

**If it goes wrong:** the lists come from Lidarr. Create what is missing there, then select **Read again**.

### 6. Let Lidarr tag the files

Starr recognizes an album on your music server by the MusicBrainz ID in its files, **never by its name**. Lidarr doesn't write that ID by default. In Lidarr, under **Settings → Metadata**, set **Tag Audio Files with Metadata**:

- **For new downloads only** tags what Lidarr downloads from now on.
- **All files; initial import only** also tags files you have Lidarr import. Files it has already stay as they are.
- **All files; keep in sync with MusicBrainz** also changes files it has already, but only when it refreshes the artist and something about the album or its tracks has changed.

To be sure that files Lidarr already has get their tags, select **Preview Retag** on the artist's page and confirm. That works with every setting.

Without this, a finished album stays at "Coming" for the member. After about an hour it says that it takes a little longer, and the Inbox lists it under "Albums no music library lists".

### 7. Request the first album

1. Allow **Music** for a member: with the switch under **Can request** in the [invitation](/quick-start/#11-create-an-invitation), or on the member's page under **People → Members**.
2. As the member, search for an album, open it and select **Request album**.
3. If the member's requests need your approval, approve it in the **Inbox**.

**You see** the album in Lidarr, monitored and searched for. The rest of the artist stays as it was. If the artist was in Lidarr before and isn't monitored, [the request fails](/what-starr-touches/#radarr-sonarr-and-lidarr): turn on monitoring of the artist in Lidarr, then submit the request again in the **Inbox**. Once Lidarr has the files and your music server has scanned them, the member's request changes to **There** (before 0.17.0 **Available**), with a link to open it.

**If it goes wrong:** an album Lidarr doesn't know yet is tried again once a day for 30 days. **From 0.17.0** Starr also has Lidarr search again for albums it didn't find: after 1, 3, 7, 14 and 30 days, then every 30 days.

## What members see

- **Discover** with trending and popular albums, fresh releases and genres. Charts and play counts come from ListenBrainz.
- **Search** for artists, albums and songs.
- **Artist pages** with albums and similar artists. Members can follow an artist; Starr then requests what comes out, by the member's usual approval and quota.
- **For you**: what they listened to, and playlists made from it. See [Plays, mixes and sound analysis](/plays-and-mixes/) for your part.
- **There** on albums you have, or **There, in part** (before 0.17.0 **Available** and **Partly available**). An album is there in part while your server has fewer tracks than most releases of it at MusicBrainz.

## Music you already have

Albums without MusicBrainz tags look as if they were missing, and members can request them. Tag the files with a program that writes the **MusicBrainz release group ID**, such as [MusicBrainz Picard](https://picard.musicbrainz.org/), then let your music server scan them again. Starr reads your libraries every hour.

## Deezer as a second music catalog

MusicBrainz alone is enough. Its public server answers only about one request per second, so an artist page or a search that nobody opened before takes a second or two. Deezer's public API is faster, and adds a lane with its album charts to Discover. Another way is [your own MusicBrainz mirror](/musicbrainz-mirror/).

Add **Deezer** under **Services** and accept its terms: it may be used [for private, non-commercial purposes only](https://developers.deezer.com/termsofuse). Then add it under **Catalog** as in step 4. **Make priority 1** decides which of the two comes first:

- **Deezer first:** search and the pages of albums and artists ask Deezer, and MusicBrainz if Deezer fails.
- **MusicBrainz first:** Deezer steps in while MusicBrainz is overloaded or can't be reached: in search, and on the pages of albums and artists Starr has matched to Deezer before.
- **Deezer as the only catalog:** MusicBrainz stays connected under Services, and Starr asks it only for requests and followed artists. There are no labels, no genre lanes and no "Show all", and Discover shows only Deezer's charts for music.

In every case:

- Starr searches songs on Deezer. It finds a song by its title alone; MusicBrainz needs title and artist together.
- Labels and genre lanes come only from MusicBrainz, so they need it as a catalog.
- An album or artist from Deezer opens as the MusicBrainz one if MusicBrainz knows it, by its Deezer link or the album's barcode, never by name. It can then be requested. If MusicBrainz doesn't know it, the page says that it can't be requested yet. Admins in the member view also get links to add it to MusicBrainz. **From 0.17.0** members can [note a missing album](/music-without-lidarr/#albums-musicbrainz-doesnt-have-yet).
- Starr shows Deezer's data live. It stores only which MusicBrainz ID belongs to an album or artist, and **from 0.17.0** the Deezer ID of an album a member noted as missing.
