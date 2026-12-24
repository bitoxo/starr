# Faster music with your own MusicBrainz mirror

Starr gets albums, artists, labels and discographies from MusicBrainz. The public server at `musicbrainz.org` allows about one request per second per IP address, and Starr keeps to that: an artist or label page or a search that isn't cached yet costs a few requests, so a member waits a second or more for each one. If you run your own MusicBrainz mirror, Starr lifts that limit towards it, and searches, artist and album pages no longer wait for it.

## What Starr contacts for music

| Service | Host | What for |
|---|---|---|
| MusicBrainz | `musicbrainz.org`, or your mirror | Search (songs too, unless Deezer finds them), album and artist details, discographies, genre lanes on Discover. With Deezer as the only music catalog: lookups and discographies for requests and artist follows only. Always through your MusicBrainz service (music needs one), never another path |
| ListenBrainz | `api.listenbrainz.org`, `labs.api.listenbrainz.org` | The Trending, Popular and Fresh releases lanes, the order of the genre lanes and of album search results by listens, the listen counts on artist pages (the "Most played" order) and the similar artists there (from the `labs` host, kept for 30 days); it receives only MusicBrainz IDs |
| Cover Art Archive | `coverartarchive.org`, `archive.org` and its storage hosts | Album covers, through Starr's image proxy; the covers of the music lanes are also fetched ahead in the background |
| Deezer (only if you add it) | `api.deezer.com`, `cdn-images.dzcdn.net` | Artist and album search and album and artist pages: first when Deezer is music's priority 1, otherwise while MusicBrainz can't be reached (for titles mapped to Deezer before); song search, whatever its priority; the "Top albums" lane on Discover (Deezer's album charts for the country of your server's IP, which Deezer's `infos` names beside them so the lane can say which country it is); covers through Starr's image proxy. Search text and Deezer IDs are sent, nothing about members. Nothing from Deezer is stored, not even in Starr's cache, except which MusicBrainz ID a Deezer album or artist is |
| Your Lidarr | the URL you enter | Album requests |
| Your Navidrome, Jellyfin or Emby | the URLs you enter | What you already have, "Open in" |

Every request carries Starr's User-Agent, `Starr/<version> ( https://github.com/bitoxo/starr )`, and nothing about you or your members (no login and no cookies, Deezer included). A mirror replaces only the first row: ListenBrainz and the Cover Art Archive stay public and keep their limits, so with a mirror they become the slowest part. Album searches also stay in contact with ListenBrainz: the MusicBrainz IDs of the albums your mirror found (never the search text) go there once per new search, to order the results.

## What a mirror costs

MetaBrainz publishes the official setup as [musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker). Its README (read December 2026) recommends:

- with search indexes: 16 CPU threads, 16 GB RAM, 350 GB disk
- without search indexes: 2 threads, 4 GB RAM, 100 GB disk

Starr needs the search indexes: album, artist, label and song search, the genre lanes, artist pages (the albums and EPs shown first) and the daily check of followed artists use MusicBrainz's search. Keeping the database current needs a MetaBrainz access token for replication (by default once a day). Search indexes are not part of replication; the README describes live indexing as not stable yet, so rebuild the indexes now and then or newer albums show up late in Starr's search, on artist pages and for followed artists. Check the README for the current numbers and steps before you size a machine.

## Point Starr at it

1. Set up the mirror as the musicbrainz-docker README describes and make sure Starr's container can reach it. By default it listens on port 5000, so the address is something like `http://musicbrainz:5000` (no `/ws/2`).
2. In Starr, open **Services**, edit **MusicBrainz** and enter that address as the URL. Starr's connection check reads one artist from it.

That's all: there is no setting to switch on. Any address whose host is not `musicbrainz.org` or one of its subdomains (such as `beta.musicbrainz.org`) counts as your own mirror, and Starr sends it up to 10 requests per second instead of one. In a split web/worker setup the two processes share that budget the same way they share the public one. If the mirror answers "busy" (HTTP 503), Starr still pauses for a moment, as it does with the public server.

Don't point the URL at `musicbrainz.org`'s IP address or at a host name of your own that forwards to it: Starr would treat it as a mirror and send more than the public server allows, and MusicBrainz blocks addresses that do.

To go back, set the URL to `https://musicbrainz.org` again.
