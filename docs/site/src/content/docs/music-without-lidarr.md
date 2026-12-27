---
title: Music without Lidarr
description: Keep approved albums on a wishlist, add your own files, and let members note albums that can't be requested yet.
---

**From 0.17.0.** If you buy or rip your music yourself, use Starr's wishlist instead of Lidarr. Members request and you approve as usual. An approved album then stands on a list until your music server has it. Starr searches for nothing and downloads nothing: you add your own files.

## Set up the wishlist

You need a music server that Starr supports: Navidrome, Jellyfin or Emby. Starr sees there when an album has arrived.

1. Connect MusicBrainz and your music server, as in [steps 1 and 3 of the music guide](/music/#1-connect-musicbrainz).
2. Open **Media stack → Categories → Music**. In the tab **Services**, choose MusicBrainz under **Catalog** and select **Add**, unless it stands there already.
3. Check that the music server stands under **Open in** with your music libraries. If not, add it there and select **Choose libraries**.
4. Under **Source**, in the card **Wishlist**, select **Use the wishlist**. It needs no quality profile and no folder.
5. In the tab **Discover**, select **Save and turn on Discover**, if you haven't done so before.
6. Turn on **Offer Music to members** at the top.

**You see** "Discover ready", and **Wishlist** in the admin menu under **Requests**.

**If it goes wrong:** while **Use the wishlist** can't be selected, no music server stands under **Open in**.

## Work through the list

**Requests → Wishlist** shows each approved album with its release date, who asked for it and a link to MusicBrainz. You can filter by **Released** and **Not out yet**. Filters for albums that need you, such as **Needs attention**, appear while there are any.

1. Tag the files of the album (see below) and put them where your music server looks for music.
2. Let the music server scan.
3. Select **Check now**, or wait: Starr reads your libraries every hour. Beside the button you see when it last did.

**You see** the album leave the list; whoever asked for the album is told. If only some of the tracks are there, the album stays on the list as partly available.

**Export** saves the albums the page shows as a CSV or text file, or copies them. It doesn't include the names of members.

**Revoke** takes an album off the list and needs a reason, which the member sees. It ends the whole request, and the member's next request for the album needs your approval. Starr deletes no files.

## Tag your files

Starr recognizes an album by its **MusicBrainz release group ID**, never by its name. A tagger that uses MusicBrainz, such as [MusicBrainz Picard](https://picard.musicbrainz.org/), writes it into the files.

If an album is on your music server and still on the list, it is usually one of these:

- **The files have no MusicBrainz tags.** Tag them and scan again.
- **The music server hasn't scanned the files yet.** Start a scan there, then select **Check now**.
- **It is another edition, with fewer tracks** than MusicBrainz counts. Select **Mark arrived** on the wishlist.

After **Mark arrived** the album counts as available until you take that back, and whoever asked for it is told. The filter **By hand** shows these albums. **Put back on the list** takes it back, as long as Starr doesn't recognize the album.

## Switch between Lidarr and the wishlist

You can switch at any time, in the same place: **Use the wishlist** or **Use Lidarr**. Starr keeps the settings for Lidarr. Members are not told, and their requests and quotas stay as they are.

Open requests stay with the source they started with; only later ones go to the other. To take them along, select **Move … albums** in the block **Open albums**, which appears after switching:

- **To the wishlist:** Starr first stops Lidarr from looking for the album. An album stays with Lidarr if it is loading there, already has files, or is monitored without Starr having switched that on. While writing to Lidarr is paused, albums Starr has to stop there first stay too.
- **To Lidarr:** choose quality profile, metadata profile and root folder first. Albums that are partly there stay on the wishlist.

While you use the wishlist, you can't remove the last music server from the category.

## Albums MusicBrainz doesn't have yet

**From 0.17.0**, and with Lidarr too. Requests go by MusicBrainz IDs, so an album MusicBrainz doesn't have can't be requested. Members can note it instead:

- with **An album is missing** in a music search or on the artist's page,
- with **Note this album** on the page of an album that says "This album can't be requested yet." Such pages come from [Deezer](/music/#deezer-as-a-second-music-catalog).

The artist must be known to MusicBrainz. Starr first shows similar albums that can be requested already, also of types your music settings hide. A member can have up to 10 open notes. They stand under **Requests**, where the member can withdraw them.

A note orders nothing. Starr looks for the album at MusicBrainz every day for 30 days, then every week. Once it is there, Starr requests it for everyone who misses it, by their usual approval and quota. It does so by itself only if the Deezer link or the barcode leads to exactly one album by the same artist. If only the title fits, you get a suggestion in the **Inbox** to confirm or refuse.

**Requests → Missing albums** appears once somebody noted an album. There you can correct a note, join two, close one, or paste the link to the album at MusicBrainz yourself. **Look again** reopens a note that is no longer open.

Whoever notes an album also gets a link to add it to MusicBrainz. Only published music belongs there. A note from a Deezer page stores only the album's Deezer ID and its artist; title and cover are read live.

## Let a program read the list

A program you run can read the wishlist and report how far it is with each album. This part is experimental: see [Connect a service you run](/own-service/).
