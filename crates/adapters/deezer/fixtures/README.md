# Deezer fixtures

**Hand-written**, not recorded: the shapes follow what Starr's own check of
the public API answered (anonymous, Starr's User-Agent, 2026-12-12), with
placeholder ids, titles, labels, barcodes and image hashes. No answer here
is a copy of Deezer's catalog, and no image is committed. Starr's tests
never call Deezer.

| File | Stands for |
| --- | --- |
| `search_artist_radiohead.json` | `GET /search/artist?q=radiohead&index=0&limit=25` (one entry without an id: left out; one artist without a picture: its URLs carry an empty hash) |
| `search_album_ok_computer.json` | `GET /search/album?q=ok computer&index=0&limit=25` (`next` set: more pages) |
| `album_9000.json` | `GET /album/9000`: `upc`, `record_type`, `release_date`, `label`, `genres`, `contributors`, `artist`, `tracks.data` |
| `album_9012.json` | `GET /album/9012`: a placeholder children's story album, `genre_id` 95 (Kids) and `genres` |
| `artist_399.json` | `GET /artist/399` |
| `artist_399_albums.json` | `GET /artist/399/albums?limit=100` (no `upc` on these items) |
| `chart_albums.json` | `GET /chart/0/albums?limit=100`: albums in chart order with `position` and `artist`, no `upc` and no `release_date` (one entry without an id: left out) |
| `infos.json` | `GET /infos`: the country Deezer derives from the asking IP (`country_iso`, `country`), the one the charts are of |
| `error_no_data.json` | any unknown id (`album/0`, `artist/0`, `album/abc`): **HTTP 200** with `error.code` 800 |
| `error_quota.json` | the quota error (`code` 4, as documented; not observed) |
| `error_other.json` | any other error object |

Images live on `https://cdn-images.dzcdn.net/images/{cover|artist}/<md5>/<N>x<N>-000000-80-0-0.jpg`
(sizes 250, 500 and 1000 seen).
