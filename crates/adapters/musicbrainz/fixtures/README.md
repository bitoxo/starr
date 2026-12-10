# MusicBrainz and ListenBrainz fixtures

**Derived, not recorded**: every file is hand-written from the shapes in
the official API documentation (`MusicBrainz` `/ws/2` JSON, `ListenBrainz`
API docs); Starr's tests never call either service. See the header of
`tests/contract.rs` for what is inferred.

Later additions (read in the API docs 2026-11-06):

| File | Added |
| --- | --- |
| `ws2/release_group_ok_computer.json` | `genres[] {id, name, count, disambiguation}` (`inc=genres`), with ties in count |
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
