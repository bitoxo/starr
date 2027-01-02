---
title: Troubleshooting
description: What Starr shows when something is wrong, why, and what to do.
---

Each heading is what you see: a message in Starr, a line in the log, or a symptom. The commands assume that the container is called `starr`, as in the [quick start](/quick-start/).

Starr's log is the first place to look when the page itself doesn't open:

```sh
docker logs --tail 50 starr
```

## Starting and signing in

### "This Starr is set up for another address." or "Something went wrong." at setup or sign-in

**From 0.17.0** the message names the cause. Up to 0.16.0 it only says "Something went wrong. Try again in a moment."

You opened Starr under another address than the one in `STARR_PUBLIC_URL`. Starr shows its pages under any address, but refuses every change that comes from an unknown one. Scheme, name and port must all match: `http://localhost:7979`, `http://192.168.1.10:7979` and `https://starr.example.com` are three different addresses.

Open Starr under the address in `STARR_PUBLIC_URL`. If it should work under a second one as well, add that to your Compose file:

```yaml
    environment:
      - STARR_PUBLIC_URL=http://192.168.1.10:7979
      - STARR_ADDITIONAL_ORIGINS=http://starr.example.com:7979
```

Separate several addresses with commas. Then run `docker compose up -d`; `docker compose restart` does not read the changed file.

### "Set STARR_PUBLIC_URL and restart Starr before finishing setup."

The variable is missing. Add it to your Compose file as above and run `docker compose up -d`. This start makes a new setup token.

### The log says "invalid value" for '--public-url' or '--additional-origins'

The container restarts again and again, because Starr can't use the address in `STARR_PUBLIC_URL` or `STARR_ADDITIONAL_ORIGINS`. The end of the line says why:

- **"not an absolute URL"** or **"scheme must be http or https"**: the address lacks `http://` or `https://`.
- **"must not contain a path"**: remove everything after the name and port. Starr can't run under a path such as `/starr`.

### "That setup token isn't valid. Copy the current one from the container log."

Until the first admin exists, every start of the container makes a new token, and the old ones stop working. Show them all and take the last:

```sh
docker logs starr 2>&1 | grep "SETUP TOKEN"
```

If no line appears, setup is already done, and Starr shows the sign-in page.

### "Error: loading the secret key"

The log shows this, and the container restarts again and again:

```text
Error: loading the secret key

Caused by:
    0: cannot read or write the key file /config/secret.key: Permission denied (os error 13)
```

Starr runs as the user named under `user:` in your Compose file, and this user can't write to the folder. That happens when Docker had to create it, or when Starr ran as root before. Give the folder and everything in it to that user, then start again:

```sh
sudo chown -R 1000:1000 config
docker compose restart
```

### The log says "database disk image is malformed"

The database is damaged, and Starr can't repair it. Stop Starr and find the cause before you [restore a backup](/backups/#restore), or it happens again:

- **Docker Desktop for Mac with [two containers](/two-containers/)** that share a folder of your Mac: follow [Docker Desktop for Mac](/two-containers/#docker-desktop-for-mac) instead, which includes the backup.
- **Docker Desktop for Mac with one container:** something else opened the database while Starr ran, such as `sqlite3` or [`starr admin recover`](#locked-out-as-admin).
- **Any other setup:** look whether `config` lies on a [network share](/install/#what-starr-needs), or whether a second Starr uses the same folder.

### "Too many failed attempts. Wait 15 minutes and try again."

Five wrong passwords for one username, or twenty from one address, close the sign-in for 15 minutes.

If this hits people who typed nothing wrong, look at your reverse proxy. Without `STARR_BEHIND_PROXY=true` all of them share the proxy's address, and so its limit. See the next section.

### Sign-in fails behind a reverse proxy

- **"This Starr is set up for another address."**, or up to 0.16.0 "Something went wrong. Try again in a moment.": `STARR_PUBLIC_URL` must be the address in the browser, so usually `https://` and without a port, not the internal address the proxy uses.
- **The log says "STARR_PUBLIC_URL is https but STARR_BEHIND_PROXY is false"**: sign-in works, but Starr doesn't know that the connection is encrypted and can't tell visitors apart. Set `STARR_BEHIND_PROXY=true` if Starr can be reached only through the proxy.
- **The log says "STARR_BEHIND_PROXY is set but a request had no usable X-Forwarded-For"**: the proxy doesn't pass on the visitor's address. Let it send `X-Forwarded-For` and `X-Forwarded-Proto`. The line also appears if somebody signs in directly, past the proxy.
- **The log says "X-Forwarded-* came from a peer that is not a loopback or private address"**: the proxy reaches Starr from a public address, and Starr ignores what it says about visitors. Connect the two over a private network or a shared Docker network.

[Reverse proxy and HTTPS](/reverse-proxy/) has complete setups for nginx, Caddy and Traefik.

### Locked out as admin

Starr sends no reset emails. Another admin can make you a new link. If no admin can sign in, make one on the server, with your username instead of `admin`:

```sh
docker exec starr starr admin recover admin
```

With Docker Desktop for Mac and a folder of your Mac, stop Starr for this, because the command can crash a busy Starr and [damage the database](/two-containers/#docker-desktop-for-mac):

```sh
docker compose stop
docker compose run --rm starr admin recover admin
docker compose start
```

It prints a link to set a new password. The link works once, within 7 days; your old password stays valid until then. The command also lets a suspended admin in again.

If you lost your authenticator app and your recovery codes as well, turn off two-step verification with it:

```sh
docker exec starr starr admin recover admin --reset-totp
```

This signs the admin out everywhere, and only the new link lets them back in.

"no admin account" means that the username is wrong. With `--create` and an unused username, the command creates another admin. The name of a removed admin stays taken. Every recovery is in the audit log.

## Connecting services

### "Starr could not reach the service. Check the URL and that it is running."

- **The address says `localhost` or `127.0.0.1`.** Inside a container that is the container itself. Use the machine's IP, such as `http://192.168.1.10:7878`.
- **The address is a container name**, such as `http://radarr:7878`. It works only if both containers share a Docker network. Two Compose projects don't by default.
- **The service is stopped, or listens on another port.** Open the same address in a browser.

### "Nothing answered at this URL. Check the URL base."

Something runs at this address, but not where Starr looks. If you open the service under a path, such as `http://192.168.1.10:7878/radarr`, enter the address with that path.

### "The service rejected the credentials."

Copy the API key again. In Radarr it is under **Settings → General**, in the **Security** section. Navidrome has no API key: enter the username and password of one of its admins again.

### "This is TMDB's API key. Paste the API Read Access Token instead"

TMDB's API page shows two keys. Starr needs the long one, the **API Read Access Token**, not the short **API key**.

### "This version is older than Starr supports. Starr stays read-only."

Update the service. [Services and versions](/services/) lists the minimum for each one, and says what still works until then. Afterwards select **Check now** in the row of the service.

## Discover and requests

### "Discover is still being set up"

Members see this instead of titles when none of their categories is ready. Open **Media stack → Categories** and the category. The top of the page says what is missing, most often "Discover waits for a saved relevance": open the tab **Discover** and select **Save and turn on Discover**. [Discover stays closed](/categories/#discover-stays-closed) goes through all the messages.

### "The sky is still dark"

This member has no category. Invitations have none switched on by default. Open the member under **People → Members**, turn on the categories under **Entitlements** and select **Save entitlements**.

### "Requests in this category aren't open yet."

The category has no source, or the source lacks a setting. The admin sees "Requests closed" on the category's page. Set the source there, then choose a quality profile and a root folder in the tab **Source** and select **Save source settings**.

If it worked before, or that doesn't help, see [Requests stay closed](/categories/#requests-stay-closed).

### I can't find the request button as admin

Admins can't request. Invite yourself as a member, then link that profile and [switch to the member view](/members/#admins-are-not-members).

### Approved, but nothing arrives

Look at the request under **Requests → Requests** in the admin menu:

- **Approved** for more than a few minutes: Starr can't reach Radarr. It tries up to five times within about half an hour, then the request moves to the Inbox. **From 0.17.0** the list says when the next try is, and the request itself says why; titles that wait for you are under **Needs you**, and say so with what is needed instead of the two states **Failed** and **Held** below.
- **Failed**: Radarr refused it. The **Inbox** says "Radarr could not take it." and gives the reason under **Technical details**, for example a root folder that no longer exists. Fix that in Radarr, then select **Submit again**.
- **Searching**: the movie stands in Radarr, and Radarr hasn't found it yet. From here on Radarr decides. Open the movie there and check that an indexer and a download client are set up, and that the movie is already released: unless you change **Minimum availability** in the tab **Source**, Radarr waits for that.
- **Held – Radarr paused**: somebody paused writing to Radarr. The **Inbox** lists it under **Paused**, where you can resume.

## Music

### Music pages are slow

The public MusicBrainz server allows about one request per second, and Starr keeps to that. An artist page or a search that nobody opened before takes a second or two; after that it comes from Starr's cache, as Discover does. Two things make it faster:

- Add [Deezer as a second music catalog](/music/#deezer-as-a-second-music-catalog) and give it priority 1.
- Run [your own MusicBrainz mirror](/musicbrainz-mirror/). Starr then lifts the limit.

### An open album stands still

**From 0.17.0**, if you have [music without Lidarr](/music-without-lidarr/):

- **"… couldn't be read" after Check library:** Starr can't read your music server, so it doesn't see new albums. Check that the server is running, then select **Check library** again. If it stays off, the **Inbox** says so too.
- **"… no longer calls" in the Inbox:** Starr's sorter or a service of yours is stopped, and albums wait for it. Start its container again. See [when the sorter is stopped](/sorter/#when-it-is-stopped).
- **Needs attention:** under **Requests**, **Filter → Music** has this choice. It shows these albums, and those where the Inbox asks whether an album on your music server is the right one, each with a reason. For those from the sorter, see [what the reasons mean](/sorter/#when-an-album-needs-you).
- **You put files into the sorter's incoming folder, and nothing happens:** the folder may have the wrong name. [Only the sorter's log says so](/sorter/#sort-files-of-your-own).

### An album I have can still be requested

Starr recognises an album by the MusicBrainz ID in its files, not by its name. If the files have no MusicBrainz tags, Starr doesn't know that the album is there. Tag them with a program that uses MusicBrainz, or let Lidarr do it with its setting **Tag Audio Files with Metadata**, which is off by default. Then let your music server scan the files again.

**From 0.17.0**, if you have music without Lidarr, Starr also [matches open albums](/music-without-lidarr/#files-without-musicbrainz-tags) whose files have no such tags, and you can mark an album as arrived yourself.

## Still stuck?

Ask in [Discussions](https://github.com/bitoxo/starr/discussions/categories/q-a). Say which version you run (**System → About**) and what the log shows. Remove tokens, links and addresses first.
