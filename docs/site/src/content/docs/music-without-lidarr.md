---
title: Music without Lidarr
description: Let Starr look after approved albums, add your own files, and let members note albums that can't be requested yet.
---

**From 0.17.0.** If you buy or rip your music yourself, choose Starr instead of Lidarr as the source. Members request and you approve as usual. An approved request then stays open until your music server has the album. Starr searches for nothing and downloads nothing: you add your own files, or [a program of yours](#let-a-program-get-the-albums) does.

## Set it up

You need a music server that Starr supports: Navidrome, Jellyfin or Emby. Starr sees there when an album has arrived.

1. Connect MusicBrainz and your music server, as in [steps 1 and 3 of the music guide](/music/#1-connect-musicbrainz).
2. Open **Settings → Music**, and there **Catalogs and music servers**. Choose MusicBrainz under **Catalog** and select **Add**, unless it stands there already.
3. Check that the music server stands under **Open in** with your music libraries. If not, add it there and select **Choose libraries**.
4. Under **Who brings the albums?**, in the card **Starr**, select **Use Starr**. It needs no quality profile and no folder. Which quality you want stands below; your services are told.
5. Open **Discover** and select **Save and turn on Discover**, if you haven't done so before.
6. Turn on **Offer Music to members** at the top.

**You see** "Discover ready", and **In use** in the card **Starr**.

**If it goes wrong:** while **Use Starr** can't be selected, no music server stands under **Open in**.

## Work through open albums

**Requests** lists each album once, with everybody who asked for it. Under **Filter** there is **Music**: **All open albums at Starr** shows what still waits for your music server; albums still open at Lidarr are not among them until you [move them](#switch-between-lidarr-and-starr). **Nothing found**, **Needs attention** and **Not out yet** narrow the list down. Open an album to see where it stands, what a service or the sorter said about it, and when your services look again. Its link to MusicBrainz is under **History and details**.

1. Tag the files of the album (see below) and put them where your music server looks for music. Or let [Starr's sorter](/sorter/#sort-files-of-your-own) do both.
2. Under **Services**, select **Check library** at your music server: Starr has it scan for new music and reads its albums after that. Above the button you see when it last read them. If the server can't be read or doesn't scan, it says why there.

Starr has a server scan at most every 5 minutes. If you select **Check library** again before that, Starr reads the albums as they are, and the scan follows. Without it Starr reads your libraries every hour, and finds what the server has scanned by itself.

**You see** the request as available; whoever asked for the album is told. If only some of the tracks are there, the album stays open and shows how many, for example "11 of 12 tracks". Starr expects as many tracks as most releases of the album have at MusicBrainz, or, if [Starr's sorter](/sorter/#what-it-does-with-an-album) sorted it, as many as that edition has.

### Scans on your music server

Starr also starts a scan when [the sorter](/sorter/) has sorted an album, or [a service of yours](/own-service/) has delivered one and you have no sorter. It waits a minute for more albums, so that they share a scan, and at least five minutes between two scans. If a scan runs already, Starr waits for its end.

- **Navidrome** does a quick scan. It covers all its libraries.
- **Jellyfin and Emby** scan only the libraries you assigned to the category **Music**, or all with music if you assigned none.

If the server has scanned and doesn't show the album, the album is marked as not recognized at once. If it can't be asked to scan, Starr tries again for a day, and the album is marked after an hour as long as Starr doesn't find it.

If the sorter [replaced old files](/sorter/#old-music-in-the-way) for an open album, the server may still list those, and they no longer play. So the album only counts as available once the server has scanned, or shows other files than before. If Starr can't tell, for example because scans are turned off, it goes by what the server lists an hour later.

**To turn this off,** open the music server under **Services** and switch off **Scan for new albums**. There are no scans either while writes to the server are paused; in Navidrome that is also what pausing the playlists does. Then start them there yourself; **Check library** only reads.

**Export**, in **Requests** once you filter by open albums, saves the albums shown as a CSV or text file, one line for each, or copies them. It doesn't include the names of members.

**Revoke** ends the whole request and needs a reason, which the member sees. If several members asked for an album, Starr looks for it until you have revoked all their requests; you can select several at once. A member's next request for the album needs your approval. Starr deletes no files. If one of your services was loading the album, half of it can be left in its folder. [The sorter usually clears it](/sorter/#what-your-services-leave-behind); without the sorter it stays until you delete it.

## Tag your files

Starr recognizes an album for certain by its **MusicBrainz release group ID**. A tagger that uses MusicBrainz, such as [MusicBrainz Picard](https://picard.musicbrainz.org/), writes it into the files.

If an album is on your music server and its request still open, it is usually one of these:

- **The files have no MusicBrainz tags**, and it isn't clear that they are this album (see below). Answer the question in the **Inbox**, or tag them and scan again.
- **The music server hasn't scanned the files yet.** Select **Check library**. If you [turned the scans off](#scans-on-your-music-server), start one there first.
- **It is an edition with fewer tracks** than most releases of the album have, and Starr's sorter didn't sort it. Select **Change something → Mark arrived** in the request.

After **Mark arrived** the album counts as available until you take that back, and whoever asked for it is told. The filter **Marked by hand** shows these albums. **Take back “Mark arrived”** undoes it, as long as Starr doesn't recognize the album.

### Files without MusicBrainz tags

For an album that is open without Lidarr, Starr also looks at the albums on your music server that have no such ID:

- **It is clear:** artist, title, year and number of tracks agree, and exactly one album and one request fit. The album counts as arrived, and whoever asked for it is told. The filter **Matched by Starr** shows these albums. After **Undo the match** the album is wanted again, and Starr doesn't match the two again.
- **It is not clear:** artist and title agree, but the version, year or number of tracks differs or is unknown, or several albums fit. The **Inbox** then shows both sides, and you say whether it is the album. The request leads there, and its **History and details** keeps your answer. Many music servers show the year of the edition you have, not that of the first release, so remasters often end up here.

If such an album disappears from your music server, Starr looks for it again. If it finds nothing, it asks you in the **Inbox**; until you answer, the album stays available. Once the files carry the ID, Starr goes by that.

This works only for these albums. Albums nobody asked for still need the ID.

## Switch between Lidarr and Starr

You can switch at any time, in the same place: **Use Starr** or **Use Lidarr**. Starr keeps the settings for Lidarr. Members are not told, and their requests and quotas stay as they are.

Open requests stay with the source they started with, and a later request for the same album joins them there, unless it failed there. All others go to the new source. To take the open ones along, select **Move … albums** in the block **Open albums**, which appears after switching:

- **To Starr:** Starr first stops Lidarr from looking for the album. An album stays with Lidarr if it is loading there, is only partly there, or is monitored without Starr having switched that on. An album that is complete there but that your music server doesn't show moves too, and nobody loads it again. While writing to Lidarr is paused, albums Starr has to stop there first stay too.
- **To Lidarr:** choose quality profile, metadata profile and root folder first. Albums that are partly there stay with Starr.

While music uses Starr, you can't remove the last music server from the category.

## Leave Lidarr for good

[Leaving Lidarr](/leaving-lidarr/) takes you through it in the right order: no request fails, and the artists Lidarr watches aren't forgotten. It also says what to turn off in Lidarr so that no album is loaded twice.

## Albums MusicBrainz doesn't have yet

**From 0.17.0**, and with Lidarr too. Requests go by MusicBrainz IDs, so an album MusicBrainz doesn't have can't be requested. Members can note it instead:

- with **An album is missing** in a music search or on the artist's page,
- with **Note this album** on the page of an album that says "This album can't be requested yet." Such pages come from [Deezer](/music/#deezer-as-a-second-music-catalog).

The artist must be known to MusicBrainz. Starr first shows similar albums that can be requested already, also of types your music settings hide. A member can have up to 10 open notes. They stand under **Requests**, where the member can withdraw them.

A note orders nothing. Starr looks for the album at MusicBrainz every day for 30 days, then every week. Once it is there, Starr requests it for everyone who misses it, by their usual approval and quota. It does so by itself only if the Deezer link or the barcode leads to exactly one album by the same artist. If only the title fits, you get a suggestion in the **Inbox** to confirm or refuse.

**Requests → Missing albums** appears once somebody noted an album. There you can correct a note, join two, close one, or paste the link to the album at MusicBrainz yourself. **Look again** reopens a note that is no longer open.

Whoever notes an album also gets a link to add it to MusicBrainz. Only published music belongs there. A note from a Deezer page stores only the album's Deezer ID and its artist; title and cover are read live.

## Let a program get the albums

Programs you run can get the albums from Starr and report how far they are. You can have several, and Starr asks them in your order: see [Connect a service you run](/own-service/).

What they bring, Starr's sorter can tag, name and put into your music folder: see [Let Starr sort the files](/sorter/). It does the same with [files you bring yourself](/sorter/#sort-files-of-your-own).

Both are experimental.

## Call Starr's API

**From 0.17.0.** You answer what [the sorter](/sorter/) asks in the **Inbox** or in the request, and the request also shows what it decided. An album Starr couldn't hand over has **Submit again**. Only starting an album over that your services didn't find, or had a problem with, has no button. An admin can also do all of this in a terminal with `curl`.

### Sign in

Paste this into `bash` or `zsh`, with the address at which you open Starr, without a slash at the end:

```sh
STARR=http://192.168.1.10:7979
COOKIES=$(mktemp)
starr() {
  curl -sS -w '%{stderr}\n%{http_code}\n' -b "$COOKIES" -c "$COOKIES" \
    -H "Origin: $STARR" -H 'Content-Type: application/json' "$STARR$1" "${@:2}"
}
ask() {
  printf '%s: ' "$1" >&2; IFS= read -rs answer; echo >&2
  printf '%s' "$answer" | sed 's/[\\"]/\\&/g'
}
```

`starr` calls Starr and shows the answer and its status. It sends the header `Origin`, without which Starr refuses every change. `ask` asks for a secret, so that it is neither on the screen nor in the history of your shell.

Then sign in, with your username instead of `admin`:

```sh
printf '{"username":"admin","password":"%s"}' "$(ask Password)" | starr /api/v1/auth/login -d @-
```

**You see** `200`. With two-step verification it is `202` and a `pendingToken`; copy that and go on with

```sh
printf '{"pendingToken":"%s","code":"%s"}' "$(ask pendingToken)" "$(ask Code)" | starr /api/v1/auth/login/totp -d @-
```

**If it goes wrong:** `auth.origin_mismatch` means that the address isn't the one in `STARR_PUBLIC_URL`. `auth.invalid_credentials` is a wrong username or password, `auth.invalid_code` a wrong or used code. After `auth.login_expired`, begin again with the password.

### The calls

Put your own number in place of `42`, the album: the last column of the [export](#work-through-open-albums). `200`, `201` and `204` mean that it worked, `202` that Starr does it in the background.

**What the sorter asks,** as described in [Choose the edition](/sorter/#choose-the-edition) and [Replace old files](/sorter/#replace-old-files). Read the question, then give one of the two answers. `question` is the `id` of the question, `edition` the `id` of the edition you choose:

```sh
starr /api/v1/admin/acquisitions/42/sorting
starr /api/v1/admin/acquisitions/42/sorting/edition -X PUT -d '{"question":"…","edition":"…"}'
starr /api/v1/admin/acquisitions/42/sorting/replace -X POST -d '{"question":"…"}'
```

**What the sorter decided by itself,** and why, is under `deliveries` of the request, with what the files were when they came. `7` is the number of the request, not of the album:

```sh
starr /api/v1/admin/requests/7
```

**Start an album over,** if it failed or nobody found it and you have removed the cause. You need not revoke it and request it again. The first of your services that isn't paused gets it at once, even if another one has it or has delivered it already:

```sh
starr /api/v1/admin/acquisitions/42/retry -X POST
```

When you are done, sign out:

```sh
starr /api/v1/auth/logout -X POST; rm "$COOKIES"
```
