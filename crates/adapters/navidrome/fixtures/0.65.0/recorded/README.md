# Recorded Navidrome 0.65.0 play history

Recorded 2026-12-19 from a throwaway container
(`deluan/navidrome:0.65.0`) over five generated tones with placeholder
tags; plays were made through `/rest/scrobble`. No real library, account or
name was involved. `token`, `subsonicSalt` and `subsonicToken` of the login
are redacted, everything else is as answered.

| File | Request |
| --- | --- |
| `rest_ping_no_creds.json` | `GET /rest/ping?v=1.16.1&c=starr&f=json` without credentials |
| `auth_login.json` | `POST /auth/login` of the account `mia` |
| `auth_login_refused.json` | the same with a wrong password (HTTP 401; an unknown user gets the same) |
| `scrobble.json` | `GET /api/scrobble?_sort=id&_order=ASC&_start=0&_end=1000` as `mia` (`X-Total-Count: 10`) |
| `song.json` | `GET /api/song?id=…&id=…` with the five IDs of those plays |
| `song_list.json` | `GET /api/song?_start=0&_end=500&_sort=id&_order=ASC` as the admin of another throwaway container with six generated tones, one of them deleted after the scan (`missing`; `X-Total-Count: 6`); 0.58.0 answers the same shape |
| `artist.json` | `GET /api/artist?id=…&id=…` with the artists of those songs |

0.64.0 answered every request the same way. What the files do not show:

- 0.63.2 has no `/api/scrobble`: 404, `404 page not found`.
- The plays are the logged-in account's own, whoever asks.
- With `ND_ENABLESCROBBLEHISTORY=false` the list is empty with
  `X-Total-Count: 0`, like that of an account that never played anything.
- An ID that does not exist, was purged, or lies in a library the account
  cannot see is left out of `song.json`; a song whose file is missing but
  not purged stays.
- Purging a missing file also deletes its plays: later ones move up.
- `participants` carry no MusicBrainz IDs, neither here nor in
  `/api/song/{id}`; plays sent to ListenBrainz do.
- The sixth `POST /auth/login` within 20 seconds gets 429 with
  `Retry-After: 20`, whatever the user names.
