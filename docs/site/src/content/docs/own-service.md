---
title: Connect a service you run
description: The experimental interface with which programs of yours get the albums Starr wants and report how far they are.
---

:::caution[Experimental, from 0.17.0]
This interface can change in any release until this page says otherwise. Every answer with albums carries the version of the interface, which is `2` in 0.17.0. Let your program stop when it reads another one.
:::

With [music without Lidarr](/music-without-lidarr/), approved albums wait until your music server has them. A service you run, a small script for example, can get these albums from Starr, bring the files and report how far it is. You can run several, and Starr asks them one after the other. This page describes all of the interface; [Build your own adapter](/build-an-adapter/) is the quicker way in.

- Your service calls Starr. Starr never calls your service, needs no address of it, and learns nothing about how it works.
- Starr says what the album is, and never who wants it or how many do.
- **An album is with one service at a time.** An album in your list is yours until you pass it on.
- **A report never finishes a request.** An album has arrived when your music server has it, which Starr reads there itself, or when an admin selects **Mark arrived**.

What you add to your library, and whether you may, is up to you.

## Connect your own service

1. Open **Services**. Under **Get and sort music**, find **Services you run**. It is there once Starr is the [source of music](/music-without-lidarr/#set-it-up).
2. Select **Connect your own service**, give it a name, and confirm with your admin password, and with a code if two-step verification is on.
3. Copy both, the key and the **Address for your service**, into it.

Starr shows the key once and stores only its hash. **New key** in the menu of a service makes the old one stop at once.

Send it with every call:

```http
Authorization: Bearer <key>
```

It opens the calls on this page and nothing else in Starr, and a login to Starr doesn't open them. Never put it in an address: addresses end up in logs. Use HTTPS unless both run on the same machine or in a network of yours.

If you restore a backup of Starr, look at the list of services afterwards: keys you replaced or removed since the backup work again.

### Several services

Each album goes to the first service in your order. The next one gets it when the service that has it

- reports `not_found` or `unavailable`,
- says nothing about the album for 24 hours, also when it never fetched it, or
- delivered only a part of the album, a day after Starr saw that. If the sorter says that all tracks are there, Starr waits for your music server instead.

A report that comes later than 24 hours still counts, unless another service has the album by then.

When all had their turn, the album rests. It starts again with the first service on the same days on which Starr searches again for an album Lidarr didn't find: 1, 3, 7, 14 and 30 days after it was wanted, then every month. If no service said anything at all, it starts again at once.

| You | What happens to the albums |
| --- | --- |
| add a service | It comes last, and gets at once the albums that rest. |
| change the order | Every service keeps what it has. The new order counts from the next album or turn. |
| pause a service | It gets nothing new. Albums it hasn't reported on go to the next one; those it has begun it may finish. |
| remove a service | Its key stops at once, and its albums go to the next one. |

An album that isn't out yet goes to nobody before its release date. If the date is unknown, it goes out at once.

If you go back to Lidarr, your services stay and still get the albums that are left. Remove them when you no longer need them.

## Say hello

```http
POST /api/v1/acquisition/hello
Content-Type: application/json

{ "version": "1.4", "state": "attention", "message": "The login expired" }
```

Call it when your service starts, and whenever its state changes. `state` is `ready`, or `attention` if the service can't go on without the admin. `message` says what for, in one line of at most 200 characters; it counts with `attention` only. `version` is your own, at most 40 characters. Both are optional.

The answer says what Starr knows you as:

```json
{ "version": 2, "name": "First", "role": "adapter", "paused": false }
```

## Get your albums

```http
GET /api/v1/acquisition/wanted
GET /api/v1/acquisition/wanted?since=<next>
```

```json
{
  "version": 2,
  "orders": [
    {
      "id": 42,
      "releaseGroup": "b1392450-e666-3926-a536-22c65f834433",
      "artist": "Radiohead",
      "title": "OK Computer",
      "primaryType": "album",
      "secondaryTypes": [],
      "releaseDate": "1997-05-21",
      "releaseDatePrecision": null,
      "released": true,
      "tracks": 12,
      "tracksOnServer": 0,
      "quality": "best",
      "status": null,
      "again": null
    }
  ],
  "next": "17",
  "more": false
}
```

| Field | Meaning |
| --- | --- |
| `id` | Starr's ID of the order, and what you report with. An album that comes back keeps it. |
| `releaseGroup` | The release group ID at MusicBrainz. May be `null`. Your files need it [as a tag](/music-without-lidarr/#tag-your-files), or Starr doesn't recognize the album on your music server. |
| `artist` | As MusicBrainz credits the album, with all of its artists: `JAY-Z & Kanye West`. |
| `primaryType`, `secondaryTypes` | `album`, `single`, `ep`, `broadcast`, `other` or `null`, and for example `live` or `compilation`. |
| `releaseDate`, `releaseDatePrecision` | May be `null`. With the precision `month` or `year` only that part is known. |
| `released` | `false` only if the date changed to a later one after you got the album. |
| `tracks` | How many tracks the album should have: if the sorter has sorted a part of it, as many as that edition has. May be `null`. |
| `tracksOnServer` | How many of them your music server has already. More than 0 means that only a part is missing, or that yours is another edition. |
| `quality` | What the admin chose under **Quality**: `best` (the best you can get, also MP3 or another lossy format if there is nothing better), `lossless` (lossless or nothing) or `compact` (compressed, to save space). If you can't get it so, report `not_found`. |
| `status` | What you reported last. `null` if the album is new to you, or came back. |
| `again` | Usually `null`. Otherwise you delivered this album before and it wasn't right: `reason` is `wrong_album` or `incomplete`, and `message` may say more. Bring something else. If that isn't right either, the next service gets the album. See [When an album comes back](#when-an-album-comes-back). |

Starr can add fields without a new version, so ignore those you don't know.

### Ask only for what changed

Pass `next` of the last answer as `since` to get only the albums you got after it. Don't compute with the value. Without `since` you get everything you have. A list has at most 100 albums. While `more` is `true`, ask again at once with the `next` you just got.

So that you miss nothing:

- Keep `next` only once you have stored the albums of that answer.
- Ask without `since` when your service starts, and about twice a day.
- Go by `id`, since an album can come more than once.

Albums you no longer have are not announced, and neither is a change to a field: the whole list has the current values. You learn it from the answer to your next report, or because the whole list no longer has the album.

### When an album comes back

It has the same `id` as before, and `status` is `null`. What `again` says depends on why it is back:

| Why | `again` |
| --- | --- |
| The sorter sent your files back. | `wrong_album` or `incomplete`, with a `message` that says why |
| An admin said that it is the **Wrong album**, or selected **Get it again**. | `wrong_album`, without a `message` |
| An admin wants better files (**Poor quality**). | `incomplete`, without a `message` |
| You passed it on, by a report, by 24 hours of silence or because your files went back twice, and it is your turn again. | `null`, or still what was said when files of yours went back last |
| You brought only a part of it, and it is your turn again. | the same; `tracksOnServer` is more than 0 |
| All services had their turn, the sorter asked about the best of what came, and an admin selected **Get it again**. | `null` |
| An admin [started the album over](/music-without-lidarr/#call-starrs-api). | `null` |
| The request was revoked, and the album requested again. | `null` |

So with `again`, a delivery of yours wasn't right. **Without it, you can't tell** whether an album you delivered before was wrong or is only wanted once more: Starr doesn't say. Unless only a part is missing, look for something other than what you brought for this `id` before, and if there is nothing, bring the same again. That is what the [sample adapter](/build-an-adapter/) does.

Don't remember that you found nothing: look anew each time.

## Look closely at one album

```http
GET /api/v1/acquisition/wanted/<id>
```

For an album you have, this gives the order again and its editions with all their tracks, so that you can tell whether the files are right:

```json
{
  "version": 2,
  "order": { "id": 42 },
  "artists": [
    { "id": "a74b1b7f-71a5-4011-9441-d0b5e4122711", "name": "Radiohead", "join": "" }
  ],
  "editions": [
    {
      "id": "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29",
      "title": "OK Computer",
      "date": "1997-06-16",
      "country": "GB",
      "status": "Official",
      "barcode": "724385522925",
      "tracks": 12,
      "media": [
        {
          "position": 1,
          "format": "CD",
          "tracks": [
            {
              "id": "9f9cf187-d6f9-437f-9d98-d59cdbd52757",
              "recording": "9f9cf187-d6f9-437f-9d98-d59cdbd52757",
              "position": 1,
              "title": "Airbag",
              "lengthMs": 284000,
              "artists": []
            }
          ]
        }
      ]
    }
  ],
  "editionsComplete": true
}
```

- `order` has the same fields as in the list.
- The first edition is the likeliest: it has as many tracks as the album should have, and is official and early. Any other will do too, if your music server then has at least `tracks` tracks.
- `join` is what stands between an artist and the next, such as ` & `. A track without `artists` is by the artists of the album.
- `date` can be only a year or a month. Not every `format` holds music: a `DVD-Video` doesn't.
- `date`, `country`, `status`, `barcode`, `format`, `recording` and `lengthMs` can be `null`.
- `editionsComplete` is `false` when there are more editions than Starr reads, about 100 of a usual album. For a sorter it is about 500.

Starr reads this from MusicBrainz, which allows one request a second for all of Starr. So ask only for an album you are working on. One service can ask **5 times a minute**, and all of them together 10 times. For a sorter, an album with more than about 100 editions counts as 4, and the answer can take some minutes when MusicBrainz is busy. If it fails, ask again later: Starr keeps what it has read. Without a `releaseGroup` there are no editions.

## Report how far you are

```http
POST /api/v1/acquisition/wanted/<id>/status
Content-Type: application/json

{ "status": "downloading", "progress": 0.6, "message": "second attempt" }
```

| `status` | When | What members see |
| --- | --- | --- |
| `accepted` | You have taken the album on. | Coming |
| `searching` | You are looking for it. | Coming |
| `downloading` | It is on its way; with `progress` from 0 to 1 if you know it. | Coming; the line of the request fills with it |
| `importing` | You are tagging or moving the files. | Coming |
| `delivered` | The files are complete and [where they belong](#where-the-files-go). You are done. | Coming, until your music server has it; after an hour "Takes a little longer" |
| `not_found` | You found nothing now, maybe later. The next service gets the album. | Coming; "Not found yet" once no service found it |
| `unavailable` | You can't get this album at all. The next service gets it. | Coming; "It can't be had at the moment" once no service can get it |
| `failed` | Something went wrong, and you will try again. The album stays yours. | Coming, "Takes a little longer"; admins also read your `message`, or that you reported a problem |

`message` is optional: one line of plain text, at most 200 characters, for admins only. Put no secrets in it. Other fields are refused.

The answer says where the order stands in Starr, as `{ "order": "open" }`:

| `order` | Meaning |
| --- | --- |
| `open` | The report was taken. |
| `arrived` | Your music server has the album, or an admin said so. Nothing left to do. |
| `withdrawn` | It isn't yours any more: nobody wants it, it moved to Lidarr, or another service has it. The report was not taken. Stop working on it. |

Repeating a report does no harm. After `not_found` or `unavailable` the album is no longer yours, so a repeated one is answered `withdrawn`.

**Report at least once a day during long work.** After 24 hours without news the next service gets the album.

After `delivered` the album leaves your list and stays with you until your music server has it, however long that takes. Starr has your music server scan for the files, at most every 5 minutes, and reads its albums after that. With a sorter, that begins once it has sorted them. Your service doesn't have to start a scan. If you [turned the scans off](/music-without-lidarr/#scans-on-your-music-server), let the server scan by itself: Starr then reads its albums early, at most every 5 minutes and for an hour. If you bring new files later, report `downloading` or `importing` first, then `delivered` again.

An admin or the sorter can say that you delivered the wrong album. Then it comes back to you with `again`, even if your music server had it already. An admin can also ask for better files than yours; then `reason` is `incomplete`. If you bring the same files again, Starr's sorter sends them back at once, whatever their names and tags are. An admin can also start an album over with the first service, whoever has it.

## Where the files go

It depends on whether you run [Starr's sorter](/sorter/).

**Without a sorter,** put them where your music server finds them, [with their tags](/music-without-lidarr/#tag-your-files), and report `delivered`.

**With a sorter,** you need neither tags nor the right place:

1. Put all files of the album into the folder `<id>` in the incoming folder, with the `id` of the order. That it is there, and where, your service learns from its own settings: Starr doesn't know the folder.
2. When all of them are there and complete, add an empty file named `.done`.
3. Then report `delivered`: the sorter doesn't look at the folder before. From then on it belongs to the sorter: don't change it, and don't wait for it to go away.

Use only folders named after an `id` you got. The folder `own` beside them is the admin's: never write or delete anything there.

Run your service as the same user as the sorter, which has to move your files. Use FLAC, MP3, M4A, Ogg Vorbis or Opus. Tags help, above all MusicBrainz IDs; otherwise name the files with number and title, such as `01 - Airbag.flac`.

### What the sorter accepts

The sorter compares your files with the album's editions, the same ones you get when you [look closely at one album](#look-closely-at-one-album). So you can check most of this before you deliver:

| Rule | If not, it comes back as |
| --- | --- |
| **Length:** every file is at most 12 seconds shorter or longer than its track (`lengthMs`). One file that is clearly a track by its ID or title, but not by its length, sends the whole album back. Tracks for which no edition has a length aren't checked. | `incomplete` |
| **Which track it is:** each file has a MusicBrainz track or recording ID in its tags, or a title that fits, along with the number or the length. Number and length alone count within 3 seconds; if more than a quarter of the files have no more than that, there must be at least three, and they must fit no other edition. | `wrong_album` |
| **Names:** album and artist in the tags, if there are any, are those of the order, and so is a release group ID (`releaseGroup`). Additions such as "(Deluxe Edition)" don't matter, but others can make it another album. A file with the right track or recording ID may have other names. | `wrong_album` |
| **Enough of it:** the files have every track of one edition, or at least three quarters of them belong to one. Missing tracks are no fault, unless better files are wanted. Files that are left over stay in the folder. | `wrong_album` |
| **Whole files:** none is damaged, and at least one is in a format named above. | `incomplete` |
| **Better, if an admin wants better files:** they have every track of the edition and every one that is there now, and aren't of lower quality. | `incomplete` |
| **Not the same again:** the files weren't refused for this album before. | as the first time |

There are exceptions, such as a length that two services bring. [How it decides](/sorter/#how-it-decides) has them. What [the sorter can't sort](/sorter/#it-cant-sort-them), such as too many files, doesn't come back: it waits for the admin. With [old music in the way](/sorter/#old-music-in-the-way), an album may wait for the admin too.

If the files aren't right, the album comes back to you with [`again`](#get-your-albums). The sorter has then moved the old ones away. If a folder for the order is there all the same when you begin, empty it before you report `downloading`, and take away `.done` before anything else.

If Starr answers `withdrawn` while you load, leave the folder as it is: another service may be writing there already. If you had reported `downloading` or `importing`, the sorter [puts it away](/sorter/#what-your-services-leave-behind) once nobody needs it; without a sorter, nothing clears it.

## What Starr tells you

In the list of services, each one is **Connected**, **Not used yet**, **Paused**, **Silent** (no call for 24 hours) or **Needs attention** (it said so itself).

The Inbox has entries under **Stuck**. Each is one entry, however many albums it is about, and names up to five of them, with links to their requests:

- **A service needs you or has a problem:** it said hello with `attention`, or reported `failed`. One entry for each service, with its latest `message`. It goes away with the next hello or report, or 24 hours after `failed`. If you only reported `failed`, it stands below as a line and isn't counted, as you try again by yourself.
- **A service doesn't call:** albums wait, and it hasn't called for 24 hours, or never since it got its key. If you don't use it any more, pause or remove it. For Starr's sorter 10 minutes are enough. Remove it if you don't use it: while it is paused, delivered albums still wait for it.
- **Albums not recognized on your music server:** your music server has scanned since `delivered` and shows nothing of them, or an hour has passed and Starr doesn't know of a scan. Usually the files have no [MusicBrainz tags](/music-without-lidarr/#tag-your-files). The request says whether the server has scanned.

`not_found` and `unavailable` are no fault and don't stand there.

## Errors

The body is `{ "code": "…" }`.

| Status | Meaning | `code` |
| --- | --- | --- |
| 401 | No key, or not a current one. | `auth.unauthenticated` |
| 404 | Reporting: you never had an order with this ID. Looking closely: you don't have it now. | `acquisition.order_not_found` |
| 409 | Starr has no MusicBrainz to read the editions from. | `requests.category_not_ready` |
| 413 | The body is larger than 16 KB (256 KB for a sorter). | `acquisition.report_too_large` |
| 422 | `since` is not from an answer of Starr. | `acquisition.since_invalid` |
| 422 | Not JSON, or an unknown status, state or field; from a sorter also: no `delivery`, or `findings`, `decisions`, `delivered` or an `album` that are not as described. | `acquisition.report_invalid` |
| 422 | Only a sorter reports this status. | `acquisition.status_of_other_role` |
| 422 | `progress` is not between 0 and 1. | `acquisition.progress_invalid` |
| 422 | `message` or `version` is too long. | `acquisition.message_too_long` |
| 422 | A sorter's `code` is missing or not a short word. | `acquisition.code_invalid` |
| 429 | More than 120 calls a minute with one key, 5 for editions (10 for all services together), or 30 without a valid key. Wait the seconds in `Retry-After`. | `acquisition.too_many_requests` |
| 503 | MusicBrainz doesn't answer. Try again later. | `catalog.unavailable` |

Asking once a minute is plenty: albums usually wait for a person's approval anyway.

## A sample and a check

[Build your own adapter](/build-an-adapter/) takes you to a first delivered album in about 15 minutes. It comes with a sample adapter that delivers from a folder of your own files, and with a program that plays Starr and tells you what yours does wrong.

## The role of the sorter

[Starr's sorter](/sorter/) uses the same calls with a key of its own. You need this only if you write one yourself. There can be one, and its list has only what was delivered. That stays in it even if your music server shows the album meanwhile. It reports `sorting` and then

- `sorted`: the album is in the music folder,
- `unclear` or `rejected`: it can't go on without the admin; the album stays in its list,
- `returned`: the adapter shall bring something else, unless the album is there already.

`unclear`, `rejected` and `returned` need a `code`, a short word in small letters. With `returned` it is `wrong_album` or `incomplete`. An adapter can't report any of these. In the list of a sorter, `again` says that what was brought before wasn't right, whichever service brought it.

An album can be delivered more than once, and the admin can decide something while the sorter works. So each order in the list of a sorter also has

- `delivery`: the number of the delivery. It goes with every report. Only a `sorting` for files nobody reported has none; Starr then counts a new delivery, and its number is in the order.
- `decision`: absent, or what the admin said last about this delivery: `{ "id": "…", "basis": "…", "edition": null, "replace": null }`. Every report from then on has `"decision": "<id>"`.

If the number is an earlier one, or the last decision isn't named, Starr answers `withdrawn` and takes nothing of the report: read the order again. After a decision the order is new in the list.

With `sorted`, `album` says what is in the music folder now, also if it was there before:

```json
{
  "status": "sorted",
  "delivery": 1,
  "album": {
    "edition": "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29",
    "tracks": 12,
    "missing": { "count": 1, "first": ["12 The Tourist"] }
  }
}
```

`tracks` is how many the edition has, and `missing` those without a file, with up to 20 names in `first`: number and title, and with several discs the disc before it (`2-12 …`). Starr then expects this number instead of the usual one, and the album hasn't arrived while tracks are missing. Without `album`, the usual number counts. A Starr that doesn't know the field yet refuses the report: send it again without.

With `sorted` and `returned`, `decisions` say what the sorter decided by itself and why. With each report on files that were looked at, `delivered` lists the audio files as they came, since they carry the tags of the album later. Starr keeps both for the admin:

```json
{
  "status": "sorted",
  "delivery": 1,
  "decisions": [
    {
      "kind": "several_editions",
      "files": 11,
      "edition": { "id": "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29", "date": "1997-06-16", "tracks": 12, "fit": 11 },
      "others": [{ "id": "b1392450-e666-3926-a536-22c65f834433", "date": "1997-07-01", "tracks": 13, "fit": 11 }],
      "allKnown": true
    }
  ],
  "delivered": {
    "count": 11,
    "files": [
      {
        "path": "01 - Airbag.flac", "format": "flac", "lengthMs": 284000, "whole": true,
        "title": "Airbag", "artist": "Radiohead", "disc": null, "number": 1
      }
    ]
  }
}
```

| `kind` | With | What it says |
| --- | --- | --- |
| `several_editions` | `sorted` | Of several editions, or because not all are known (`allKnown`), the likeliest was taken. `others` has up to 10 more. |
| `edition_chosen` | `sorted` | The edition the admin chose for an earlier delivery was taken. |
| `files_left` | `sorted` | The files in `left` belong to no track of it. |
| `same_track` | `sorted` | `doubles` names for each track that came more than once which file was `taken` and which were `left`. |
| `lengths_believed` | `sorted` | The files in `lengths` don't have the length in the catalog, but another service brought the same. |
| `by_number` | `sorted` | Without titles, number, order and length fit one edition only. |
| `replaced_old` | `sorted` | The files in `old` went to the bin for these, without a question. `others` has the edition they were. |
| `kept_old` | `sorted` | The files in `old` are a whole edition, the one in `others`, and stay. What came, `edition`, was set aside; `reason` says why it doesn't take their place. |
| `other_length` | `returned` | The files in `lengths` are much shorter or longer than their track. `whole` is `false` if a file may be cut off. |
| `other_names` | `returned` | The files name `namedArtist` and `namedAlbum`. |
| `wrong_album` | `returned` | Most files are another album, as far as they say `namedArtist` and `namedAlbum`. |
| `too_little`, `not_all_fit` | `returned` | The files don't say enough, or no edition has enough of them. `edition` is the one they fit best. |
| `damaged`, `no_audio` | `returned` | `damaged` names the files that can't be used. |

`left`, `damaged` and `old` are `{ "count": 1, "first": ["…"] }`, as in `missing`. An entry of `lengths` has `file`, `track`, `recording`, `lengthMs`, `trackMs` and `whole`. A file in `delivered` can also have `album`, `albumArtist`, `bitrate` (kbit/s), `bitDepth`, `sampleRate`, `audio` (SHA-256 of the file without its tags) and the `track` it was taken for: `disc`, `position`, `title`, `lengthMs`. Only the first 100 files are listed; `count` is how many came. `"own": true` says that the admin put them there. **A Starr that doesn't know these fields refuses the report:** send it again without them.

An order of the sorter can say three things about earlier deliveries. Each is absent if there is nothing to say:

- `earlierEdition`: the edition the admin chose for one of them. It counts more than any other.
- `earlierLengths`: `[{ "recording": "…", "lengthMs": 61400 }]`, lengths another service brought and that went back for it.
- `revived`: all services had their turn. The files that went back as this delivery are in question again; Starr's sorter finds them in `.starr-returned`. Report `sorting` before you move them, and then `unclear`, not `returned`. If they are gone, `returned` with `incomplete` ends it.

If old files are in the way, `oldFiles` in the order leaves it to the sorter what becomes of them: `{ "servers": ["emby", "navidrome"] }` names the kinds of all music servers that have the album.

- **Absent:** the admin has a word on this album. Ask, with `unclear`.
- **With servers:** old files may go if no track, no quality and nothing members gave them is lost on any of these servers. [Starr's rules](/sorter/#old-music-in-the-way) say when that is so. A kind you don't know counts as a loss. The answer to `sorting` has `oldFiles` too. Report it right before you move anything, and move nothing if the servers are others by then, or `oldFiles` is absent.
- **Without any server in the list:** old files may stay, but not go.

If old files stay because they are a whole edition, report `sorted` with that edition as `album`, `kept_old`, and `delivered` with `audio` for every file. Nobody fetches the album any more then. Set the files aside before you report it, and put them back if Starr answers `withdrawn` or 422. `reason` is one of `incomplete`, `other_tracks`, `worse`, `no_better`, `unsure`, `members_lose` and `not_allowed`.

`GET /api/v1/acquisition/open` tells a sorter which folders it may touch. `ids` are the orders for which it may start on files the admin put there. `abandoned` are those that an adapter loaded, that no sorter had and that nobody has now, so that what they left can be put away. So are those whose files an admin sent back, if nobody waits for the album any more. Do that only after a day without a change, and ask again right before.

With `unclear`, `findings` say what the admin can decide:

```json
{
  "status": "unclear",
  "code": "not_all_fit",
  "delivery": 1,
  "findings": {
    "basis": "5f3a…",
    "changed": false,
    "candidates": [
      {
        "edition": "0b6b4ba0-d36f-47bd-b4ea-6a5b91842d29",
        "tracks": 12,
        "fit": 11,
        "missing": { "count": 1, "first": ["12 The Tourist"] },
        "left": { "count": 4, "first": ["13 Live.mp3", "14 Live.mp3", "15 Live.mp3", "16 Live.mp3"] },
        "reason": "not_all_fit"
      }
    ],
    "replacement": null
  }
}
```

- `basis` is a word of your own for the state of the files, up to 100 characters. It comes back in the decision. **If it isn't the state of the files any more, don't act on the decision**: decide without it, and report `"changed": true` if you still need the admin.
- `candidates`: up to 10 editions, with up to 20 names each in `first`. The admin can choose only one of these; it comes back as `edition`.
- `replacement`: `{ "token": "…", "edition": "…", "folder": "…", "files": ["…"] }`, all old files that would go, at most 1,000. The admin sees all but the `token`, a word of your own that stands for exactly these files. It comes back as `replace` once: your next report but `sorting` ends it. Report `sorting` again right before you move anything: `withdrawn` means the admin has changed their mind. Check that the files are still the same before you touch any.

Two more calls are for the sorter only. The cover of an album it has, as JPEG or PNG; 404 if there is none:

```http
GET /api/v1/acquisition/wanted/42/cover
```

And the albums it may take:

```http
GET /api/v1/acquisition/open
```

```json
{ "version": 2, "ids": [42, 57] }
```

These are the orders it may take although nobody delivered them, because the admin put the files into `own/<id>`: those it has, also the ones it has sorted until your music server has them, and those no adapter has begun to load. It takes one by reporting `sorting`.
