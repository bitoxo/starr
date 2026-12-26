# Connect a service you run to the wishlist

> [!WARNING]
> **EXPERIMENTAL** (from 0.17.0). This interface can change in any release until it says otherwise here. Every list carries the version of the interface (now `1`); let your program stop when it reads another one.

With the [wishlist](../README.md#wishlist) as the source of music, approved albums stand on a list until your music server has them. A service you run, a small script for example, can read that list and tell Starr how far it is with each album. Admins see that on the page "Wishlist" and in the request; members see the progress in their request.

- Your service calls Starr. Starr never calls your service, needs no address of it, and learns nothing about how it works.
- Starr says what the album is, and never who wants it or how many do.
- **A report never finishes a request.** An album has arrived when your music server has it (Starr reads that itself), or when an admin chooses "Mark arrived".

What you add to your library, and whether you may, is up to you.

## The key

Under Media stack → Categories → Music, "A service you run" beside the wishlist, choose "Create key". Starr shows it once and keeps only its hash. There is one key; a new one replaces it at once. The page says when it was last used.

Send it with every call:

```
Authorization: Bearer <key>
```

It opens the two calls below and nothing else in Starr, and a login to Starr doesn't open them. Never put it in an address: addresses end up in logs. Use HTTPS unless both run on the same machine or network of yours.

If you go back to Lidarr, the key stays and keeps working for the albums left on the wishlist. Revoke it when you no longer need it.

## Read the list

```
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
      "barcodes": []
    }
  ],
  "next": "17",
  "more": false
}
```

| Field | Meaning |
|---|---|
| `id` | Starr's ID of the order, and what you report with. An album that comes back keeps it. |
| `releaseGroup` | The release group ID at MusicBrainz. May be `null`. Your files need it as a tag, or Starr doesn't recognise the album on your music server. |
| `primaryType`, `secondaryTypes` | `album`, `single`, `ep`, `broadcast`, `other` or `null`, and for example `live` or `compilation`. |
| `releaseDate`, `releaseDatePrecision` | May be `null`, and may be in the future. With the precision `month` or `year` only that part is known. |
| `barcodes` | Barcodes of its editions, as far as Starr knows them. Always empty for now. |

**`since`.** Pass `next` of the last answer to get only what is new. An album is new when it came on the wishlist after that answer, or came back on it, or had no news from you for 24 hours after a report. Don't compute with the value. A list has at most 100 albums; while `more` is `true`, ask again at once with the new `next`. Without `since` you get the whole list.

So that you miss nothing: keep `next` only once you have stored the albums of that answer, ask without `since` when your service starts and about once a day, and go by `id`, since an album can come more than once. Albums that left the list are not announced; you learn it from the answer to your next report, or because the whole list no longer has them.

## Report how far you are

```
POST /api/v1/acquisition/wanted/<id>/status
Content-Type: application/json

{ "status": "downloading", "progress": 0.6, "message": "second attempt" }
```

| `status` | When | What members see |
|---|---|---|
| `accepted` | You have taken the album on. | On the list |
| `searching` | You are looking for it. | Searching |
| `downloading` | It is on its way; with `progress` from 0 to 1 if you know it. | Downloading, 60% |
| `importing` | You are tagging or moving the files. | Importing |
| `delivered` | The files are where your music server finds them. | Almost ready, until the server has it |
| `not_found` | You found nothing. | Searching, nothing found yet |
| `failed` | Something went wrong. | On the list |

`message` is optional: one line of plain text, at most 200 characters, for admins only. Put no secrets in it. Other fields are refused.

The answer says where the order stands in Starr:

| `order` | Meaning |
|---|---|
| `open` | Still wanted. The report was taken. |
| `arrived` | Your music server has it, or an admin said so. Nothing left to do. |
| `withdrawn` | No longer wanted from you: the requests were cancelled or revoked, or the album moved to Lidarr. Stop working on it. |

The last report counts, whatever came before, and repeating one does no harm. **Without news for 24 hours an album counts as open again**: the report is no longer shown, and the list offers the album anew. So repeat your report during long work. If an album comes back after `delivered`, the files are probably there already but your music server or Starr doesn't recognise them: check their tags instead of fetching them again.

## Errors

The body is `{ "code": "…" }`.

| Status | `code` | Meaning |
|---|---|---|
| 401 | `auth.unauthenticated` | No key, or not the current one. |
| 404 | `acquisition.order_not_found` | There is no order with this ID on the wishlist, and never was. |
| 413 | `acquisition.report_too_large` | The report is larger than 16 KB. |
| 422 | `acquisition.since_invalid` | `since` is not from an answer of Starr. |
| 422 | `acquisition.report_invalid` | Not JSON, or an unknown status or field. |
| 422 | `acquisition.progress_invalid` | `progress` is not between 0 and 1. |
| 422 | `acquisition.message_too_long` | `message` is longer than 200 characters. |
| 429 | `acquisition.too_many_requests` | More than 120 calls a minute (30 without a valid key). Wait the seconds in `Retry-After`. |

Asking once a minute is plenty: albums wait for a person's approval anyway.

## An example

[own-service-example.py](own-service-example.py) needs only Python. It reads the list, prints each album and reports `accepted` for it. It gets no music: that part is yours.

```
STARR_URL=https://starr.example.org STARR_KEY=<key> python3 own-service-example.py
```
