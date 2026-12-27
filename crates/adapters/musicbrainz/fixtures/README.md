# MusicBrainz and ListenBrainz fixtures

**Derived, not recorded**: every file is hand-written from the shapes in
the official API documentation (`MusicBrainz` `/ws/2` JSON, `ListenBrainz`
API docs); Starr's tests never call either service. See the header of
`tests/contract.rs` for what is inferred.

Later additions (read in the API docs 2026-11-06):

| File | Added |
| --- | --- |
| `ws2/release_group_ok_computer.json` | `genres[] {id, name, count, disambiguation}` (`inc=genres`), with ties in count; `releases[].media[]` (`inc=media`: `format`, `disc-count`, `track-count`; shape seen live 2026-12-27, counts made up) |
| `ws2/release_ok_computer_media.json` | `media[].tracks[]` (`inc=recordings+artist-credits`: `position`, `number`, `title`, `length` in ms, `artist-credit`, `recording`), a bonus disc listed out of order with one track credited to another artist and one without length; `label-info[]` (`inc=labels`). Track titles are public core data (CC0); ids are made up. |
| `ws2/artist_radiohead.json` | `genres[]` (`inc=genres`) |
| `ws2/search_release_group_genre_rock.json` | a genre lane's search answer (the release-group search shape); a third, made-up release group without listens (dropped by the ranking) |
| `listenbrainz/popularity_release_group_rock.json` | `POST /1/popularity/release-group` for that lane, in the shape seen live 2026-11-07: one object per MBID with `total_listen_count`/`total_user_count`, `null` for the unknown one; counts made up |

Genres are supplementary data under CC BY-NC-SA; the
fixtures hold only a few genre names.

Live check (read-only, 2026-11-07): a genre search returns only
releases carrying the exact tag, in search-score order (no popularity), and
MusicBrainz may answer 503 while a refresh runs; the fake for that case is
in `starr-worker` (`refresh_lists_stops_at_a_503_and_keeps_the_cached_lanes`).

Addition for the duplicate-album fix (after 0.4.2):
`listenbrainz/sitewide_release_groups_week.json` holds a made-up second row
of the same release group under another artist credit (fewer listens),
which the adapter drops; not observed live.

Addition for the artist page's default view (2026-12-10):
`ws2/search_release_group_default_view_radiohead.json` is the release-group
search `arid:<mbid> AND (primarytype:album OR primarytype:ep) NOT
secondarytype:*` over the browse fixtures' release groups (the albums and
EPs without secondary types), in the search shape. Live checks (read-only,
2026-12-10): that query returned Radiohead's studio albums and EPs and
nothing with a secondary type; `NOT secondarytype:"compilation" NOT
secondarytype:"live"` left out exactly those two types.

Addition for the artist page's listens (2026-12-10):
`listenbrainz/top_release_groups_radiohead.json` is `GET
/1/popularity/top-release-groups-for-artist/<artist mbid>` in the shape of
one live read (2026-12-10, keyless, Starr's User-Agent): a bare array, one
object per release group with `release_group_mbid`, `total_listen_count`,
`total_user_count` and `artist`/`release`/`release_group` objects (the
latter with `caa_id`, `caa_release_mbid`, `date`, `name`, `type`; the live
answer also carries `tag` and `release_color`, left out here). Trimmed to
three entries with made-up counts and cover ids: OK Computer, A Moon Shaped
Pool under an upper-case MBID (made canonical), and a made-up live bootleg
typed "Album" that is not in the MusicBrainz default view and is dropped.
The live read listed no release group without listens.

Addition for the album search order (2026-12-10):
`listenbrainz/popularity_release_group_search.json` is `POST
/1/popularity/release-group` for a made-up album search of five release
groups, in the shape of one live read (2026-12-10, keyless, Starr's
User-Agent): a bare array with one object per requested MBID, in request
order, `null` counts for an MBID ListenBrainz does not know. MBIDs and
counts are made up: two ties, one unknown and one with 0 listens.

Addition for label pages (2026-12-12), **recorded** from the public
server (read-only, one request per second, a generic User-Agent), then
trimmed: release fields Starr does not read are dropped, and each browse
page keeps a handful of its releases (the counts and offsets stay as
recorded). Label and release data is MusicBrainz core data (CC0).

| File | What |
| --- | --- |
| `ws2/search_label_ninja_tune.json` | `GET /ws/2/label?query=` (5 hits, trimmed to 3; `aliases` and `tags` dropped). `score` is an integer, `life-span.ended` is `null` in search results. |
| `ws2/label_ninja_tune.json`, `ws2/label_text_records.json` | `GET /ws/2/label/<mbid>` as recorded: `type`, `country`, `life-span {begin, end, ended}` (`ended` a boolean here), `disambiguation` (empty string when none), `label-code` (`null` when none). |
| `ws2/browse_label_ninja_tune_offset{0,2128,2228}.json` | `GET /ws/2/release?label=<mbid>&inc=release-groups+artist-credits&limit=100&offset=…` of a big label: `release-count` 2328, `release-offset`, `releases[]` each with its `release-group` (`primary-type` may be `null`, `secondary-types`, `first-release-date` may be empty, and its own `artist-credit` only with `inc=artist-credits`). Releases come in the order they were added (offset 0 holds 1990s releases, the last page 2026 ones). Picked for variety: a release group with two releases on the label, singles, remix, live, DJ-mix and soundtrack types, undated EPs, a "Various Artists" sampler and one without a primary type. |
| `ws2/browse_label_text_records_offset{0,100}.json` | the same browse for a small label (`release-count` 130). |

Addition for mapping Deezer titles (read in the API docs 2026-12-13, not
recorded): `ws2/url_deezer_album_9000.json` (one `resource`: a top-level
url with its `relations`, here a streaming relation to a release),
`ws2/url_deezer_batch.json` (several `resource`s: the URLs MusicBrainz
knows as `urls[]`; the list key is assumed by analogy with other lists),
`ws2/release_ok_computer_release_group.json` (`release/<mbid>?inc=release-groups`)
and `ws2/search_release_barcode.json` (a barcode search: releases with
`barcode` and `release-group`, two of them made-up placeholder releases
sharing one barcode across two release groups). The Deezer ids (9000,
399) are the Deezer adapter's placeholders.

Addition for the song search (2026-12-19):
`ws2/search_recording_harbor_lights.json` is `GET /ws/2/recording?query=` in
the shape of live reads (2026-12-19, keyless, Starr's User-Agent): each
recording with its `artist-credit` and every release it is on (`status`,
`date`, `track-count`, `release-group` with its types, and an
`artist-credit` that may be missing). Everything in it is made up: a song
whose album recording comes fifth, behind a sampler, a remix, a live
album and a cover, and two releases that are bootlegs only.

Addition for similar artists (2026-12-24):
`listenbrainz/similar_artists.json` is `GET /similar-artists/json` of
`labs.api.listenbrainz.org` and `listenbrainz/popularity_artist.json` is
`POST /1/popularity/artist` for the artists in it, both in the shape of live
reads (2026-12-24, keyless). All artists, IDs, scores and counts are made
up, except for the IDs of the artist asked for and of Various Artists.
