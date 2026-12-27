---
title: Connect a service you run
description: The experimental interface with which a program of yours reads the wishlist and reports how far it is with each album.
---

:::caution[Experimental, from 0.17.0]
This interface can change in any release until this page says otherwise. Every list carries the version of the interface, which is `1` in 0.17.0. Let your program stop when it reads another one.
:::

With the [wishlist](/music-without-lidarr/) as the source of music, approved albums stand on a list until your music server has them. A service you run, a small script for example, can read that list and tell Starr how far it is with each album. Admins see that under **Requests → Wishlist** and in the request; members see the progress in their request.

- Your service calls Starr. Starr never calls your service, needs no address of it, and learns nothing about how it works.
- Starr says what the album is, and never who wants it or how many do.
- **A report never finishes a request.** An album has arrived when your music server has it, which Starr reads there itself, or when an admin selects **Mark arrived**.

What you add to your library, and whether you may, is up to you.

## The key

1. Open **Media stack → Categories → Music**, tab **Services**. Under **Source**, in the card **Wishlist**, find **A service you run**.
2. Select **Create key** and confirm with your admin password, and with a code if two-step verification is on.
3. Copy the key and the **Address of the list** into your service.

Starr shows the key once and stores only its hash. There is one key; **Replace key** makes the old one stop at once. The page says when the key was last used.

Send it with every call:

```http
Authorization: Bearer <key>
```

It opens the two calls below and nothing else in Starr, and a login to Starr doesn't open them. Never put it in an address: addresses end up in logs. Use HTTPS unless both run on the same machine or in a network of yours.

If you go back to Lidarr, the key stays and keeps working for the albums left on the wishlist. Select **Revoke key** when you no longer need it.

## Read the list

```http
GET /api/v1/acquisition/wanted
GET /api/v1/acquisition/wanted?since=<next>
```

```json
{
  "version": 1,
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
      "barcodes": [],
      "released": true,
      "tracksOnServer": 0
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
| `primaryType`, `secondaryTypes` | `album`, `single`, `ep`, `broadcast`, `other` or `null`, and for example `live` or `compilation`. |
| `releaseDate`, `releaseDatePrecision` | May be `null`, and may be in the future. With the precision `month` or `year` only that part is known. |
| `barcodes` | Barcodes of its editions, as far as Starr knows them. Always empty in version 1. |
| `released` | `false` only if the album is known to come out later. Then there is nothing to find yet. |
| `tracksOnServer` | How many of its tracks your music server has already. More than 0 means that only a part is missing, or that yours is another edition. |

Starr can add fields without a new version, so ignore those you don't know.

### Ask only for what changed

Pass `next` of the last answer as `since` to get only what came after it. An album is in that list when it came on the wishlist after that answer, came back on it, or had no news from you for 24 hours after a report. Don't compute with the value. Without `since` you get the whole list.

A list has at most 100 albums. While `more` is `true`, ask again at once with the `next` you just got.

So that you miss nothing:

- Keep `next` only once you have stored the albums of that answer.
- Ask without `since` when your service starts, and about once a day.
- Go by `id`, since an album can come more than once.

Albums that left the list are not announced, and neither is a change to `released` or `tracksOnServer`: the whole list has their current values. You learn that an album is no longer wanted from the answer to your next report, or because the whole list no longer has it.

## Report how far you are

```http
POST /api/v1/acquisition/wanted/<id>/status
Content-Type: application/json

{ "status": "downloading", "progress": 0.6, "message": "second attempt" }
```

| `status` | When | What members see |
| --- | --- | --- |
| `accepted` | You have taken the album on. | On the list |
| `searching` | You are looking for it. | Searching |
| `downloading` | It is on its way; with `progress` from 0 to 1 if you know it. | Downloading 60% |
| `importing` | You are tagging or moving the files. | Importing |
| `delivered` | The files are where your music server finds them. | Arriving in Navidrome (the name of your music server), until the server has it |
| `not_found` | You found nothing. | Searching, "Nothing has been found yet." |
| `failed` | Something went wrong. | On the list; admins see "Needs attention" |

`message` is optional: one line of plain text, at most 200 characters, for admins only. Put no secrets in it. Other fields are refused.

The answer says where the order stands in Starr, as `{ "order": "open" }`:

| `order` | Meaning |
| --- | --- |
| `open` | Still wanted. The report was taken. |
| `arrived` | Your music server has it, or an admin said so. Nothing left to do. |
| `withdrawn` | No longer wanted from you: the requests were canceled or revoked, or the album moved to Lidarr. Stop working on it. |

The last report counts, whatever came before, and repeating one does no harm.

After `delivered` Starr reads your libraries early, at most every 5 minutes and for an hour, instead of once an hour. Report it only when the files are complete and in place, and let your music server scan them: Starr doesn't start its scan. Repeating `delivered` doesn't start a new hour: if you bring new files, report `downloading` or `importing` first.

**Without news for 24 hours an album counts as open again**: the report is no longer shown, and the list offers the album once more. So repeat your report during long work. If an album comes back after `delivered`, the files are probably there already but your music server or Starr doesn't recognize them. Check their tags before you do anything else.

## What the Inbox tells you

Under **Fix**, one entry each, however many albums it is about:

- **Your service has a problem:** it reported `failed`. The entry shows its latest `message`, and goes away with the next other report or after 24 hours without one.
- **Delivered albums not recognized:** an hour after `delivered`, your music server still shows nothing of them. Usually the files have no [MusicBrainz tags](/music-without-lidarr/#tag-your-files), or the server hasn't scanned them. The entry stays when the report runs out after 24 hours.
- **The service you run no longer calls:** it has used its key before, albums wait for it, and it hasn't called for 24 hours. If you don't use it any more, revoke the key.

`not_found` is no fault and doesn't stand there. On the wishlist, the filter **Nothing found** shows these albums, and **Needs attention** those of the first two entries, and albums that couldn't be put on the list.

## Errors

The body is `{ "code": "…" }`.

| Status | Meaning | `code` |
| --- | --- | --- |
| 401 | No key, or not the current one. | `auth.unauthenticated` |
| 404 | There is no order with this ID on the wishlist, and never was. | `acquisition.order_not_found` |
| 413 | The report is larger than 16 KB. | `acquisition.report_too_large` |
| 422 | `since` is not from an answer of Starr. | `acquisition.since_invalid` |
| 422 | Not JSON, or an unknown status or field. | `acquisition.report_invalid` |
| 422 | `progress` is not between 0 and 1. | `acquisition.progress_invalid` |
| 422 | `message` is longer than 200 characters. | `acquisition.message_too_long` |
| 429 | More than 120 calls a minute, or 30 without a valid key. Wait the seconds in `Retry-After`. | `acquisition.too_many_requests` |

Asking once a minute is plenty: albums usually wait for a person's approval anyway.

## An example

[own-service-example.py](https://github.com/bitoxo/starr/blob/main/docs/own-service-example.py) needs only Python. It reads the list, prints each album and reports `accepted` for it. It gets no music: that part is yours. The first lines of the file say how to start it with your address and key.
