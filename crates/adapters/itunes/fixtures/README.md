# iTunes fixtures

**Recorded** 2026-12-08 from the public iTunes Search API and Apple's
marketing RSS feed, without credentials, with Starr's User-Agent, a handful
of calls spaced out well below the ~20 calls per minute Apple allows.
Bodies are kept as Apple sent them (the Search API pads its JSON with
blank lines and answers as `text/javascript`), except where noted.

| File | Request |
| --- | --- |
| `recorded/search_history_us.json` | `GET https://itunes.apple.com/search?term=history&media=podcast&entity=podcast&country=us&limit=25` (200, `Cache-Control: max-age=86400`) |
| `recorded/search_unknown_country.json` | the same with `country=xx` (400, body decompressed) |
| `recorded/lookup_podcast_1451109634.json` | `GET https://itunes.apple.com/lookup?id=1451109634&country=us` (a podcast) |
| `recorded/lookup_artist_125443881.json` | `GET https://itunes.apple.com/lookup?id=125443881&country=us` (the id of that podcast's artist: `wrapperType: artist`, no `kind`) |
| `recorded/lookup_unknown.json` | `GET https://itunes.apple.com/lookup?id=1&country=us` (`resultCount: 0`) |
| `recorded/charts_top_us.json` | `GET https://rss.marketingtools.apple.com/api/v2/us/podcasts/top/100/podcasts.json` (200; the first try answered 502). **Trimmed** to 32 of the 100 places (order kept, fields untouched) so the fixture holds general-interest shows only. |

Every artwork URL in these answers is on `https://is1-ssl.mzstatic.com`.
