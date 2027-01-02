---
title: Quick start
description: From an empty folder to a member's movie request that you approved and that stands in Radarr.
---

At the end of this page, a member of your Starr has asked for a movie, you have approved it, and it stands in Radarr. The page takes one way there: Docker Compose, movies only, on your home network. Series, music, your media servers and HTTPS can follow later.

## Before you begin

You need

- a Linux machine with Docker and Docker Compose, and its address in your network, such as `192.168.1.10`. If your user may not run Docker, put `sudo` before the `docker` commands,
- Radarr 5.0 or newer that already works, with a root folder and a quality profile. It may run on the same machine or on another one,
- a free account at [themoviedb.org](https://www.themoviedb.org/) (TMDB), where Starr gets titles and posters.

## Start Starr

### 1. Create the folders

```sh
mkdir -p starr/config
cd starr
sudo chown 1000:1000 config
```

Starr runs as user 1000 and keeps everything it stores in `config`.

**You see** nothing: these commands print no output. Stay in this folder for the next steps.

**If it goes wrong:** don't skip the folder. If it is missing, Docker creates it as root, and Starr can't write to it.

### 2. Save the Compose file

Save this as `compose.yaml` in the folder `starr`, and replace `192.168.1.10` with the address of your machine:

```yaml
services:
  starr:
    image: ghcr.io/bitoxo/starr:latest
    container_name: starr
    user: "1000:1000"
    environment:
      - STARR_PUBLIC_URL=http://192.168.1.10:7979
    volumes:
      - ./config:/config
    ports:
      - "7979:7979"
    restart: unless-stopped
```

Then check it, still in the folder `starr`:

```sh
docker compose config --quiet
```

**You see** nothing if the file is right, and an error with its place if it is not.

**If it goes wrong:** keep the `http://` and add nothing after the port. Starr doesn't start with an address like `192.168.1.10:7979`.

### 3. Start it

```sh
docker compose up -d
```

**You see** `Container starr Started`.

### 4. Copy the setup token

```sh
docker logs starr 2>&1 | grep "SETUP TOKEN"
```

**You see** a line like `SETUP TOKEN: kX3…`. Copy what stands after the colon.

**If it goes wrong:** no line yet? Wait a few seconds and repeat the command. Several lines? Take the last one: until setup is done, every start makes a new token. If there is still none, `docker logs starr` says why, and [Troubleshooting](/troubleshooting/#error-loading-the-secret-key) knows the most common reason.

### 5. Create your admin account

1. Open the address from your Compose file, here `http://192.168.1.10:7979`, in a browser.
2. Paste the setup token.
3. Choose a username (3 to 32 characters, lowercase) and a password (at least 8 characters).
4. Select **Create admin account**.

**You see** the **Inbox** with "Finish setting up Starr".

**If it goes wrong:** "This Starr is set up for another address." (up to 0.16.0: "Something went wrong. Try again in a moment.") means that you opened Starr under another address than the one in `STARR_PUBLIC_URL`, for example `localhost` or the machine's name. Use exactly that address.

## Connect TMDB and Radarr

### 6. Connect TMDB

1. In the menu, open **Services** and select **Add service**. (Up to 0.16.0 it stands under **Media stack**, together with **Categories** and **Accounts**. These are now under **Settings** and **People**, and what was under **System** is under **Settings** too.)
2. Choose **TMDB**, then **Continue**.
3. Select **Open TMDB's API page** and sign in there. Copy the **API Read Access Token**.
4. Paste it in Starr, leave the URL as it is, and select **Connect and check**.

**You see** "TMDB is connected". Select **Done**.

**If it goes wrong:** TMDB shows two keys. Starr needs the long one. With the short one it answers "This is TMDB's API key. Paste the API Read Access Token instead".

### 7. Connect Radarr

1. In Radarr, open **Settings → General** and copy the API key from the **Security** section.
2. In Starr, select **Add service**, choose **Radarr**, then **Continue**.
3. Enter Radarr's address with the machine's IP, such as `http://192.168.1.10:7878`, and the API key. If you open Radarr under a path such as `/radarr`, add that too. Select **Connect and check**.

**You see** "Radarr is connected". Starr sends nothing to Radarr yet.

**If it goes wrong:** "Starr could not reach the service" often means that the address says `localhost`. Inside a container that is the container itself, not your machine. Select **Correct the details** and use the IP.

## Open the category Movies

### 8. Give Movies its services

1. Select **Set up Movies** in the window that says Radarr is connected. Closed it already? The same page is under **Settings → Movies**.
2. Turn on the switch **Offer Movies to members**.
3. Under **Add a catalog**, choose TMDB and select **Add**.
4. Under **Set the source**, choose Radarr and select **Add**.

**You see** two notes at the top of the page: "Discover waits for a saved relevance" and "Requests closed". The next two steps remove them.

### 9. Turn on Discover

On the same page, open the tab **Discover** and select **Save and turn on Discover**. You can leave every field as it is and narrow it down later.

**You see** "Discover ready" at the top.

**If it goes wrong:** this step is easy to miss, because nothing here has to be filled in. Until you save once, members find Discover empty.

### 10. Open requests

Open the tab **Source**, choose a **Quality profile** and a **Root folder** from Radarr's own lists, and select **Save source settings**.

**You see** "Requests closed" disappear.

**If it goes wrong:** empty lists come from Radarr. Create the root folder or the profile there, then select **Read again**.

## Invite a member and approve a request

Admins can't request anything in Starr. That takes a member, so you now invite one: yourself, to try it out.

### 11. Create an invitation

1. In the menu, under **People**, open **Invitations** and select **Create invitation**.
2. Under **Can request**, turn on **Movies** with the switch beside it. Leave **Approval** selected.
3. Select **Create link**.
4. Select **Copy**. Up to 0.16.0 the button works only over HTTPS, which this setup doesn't have: click into the field with the link and press Ctrl+C instead.

**You see** "Invitation ready" and the link.

**If it goes wrong:** no category is on by default, and Starr creates the link all the same. The member then sees no movies. Starr shows a link only once, so paste it into the private window of the next step before you select **Done**. If you lose it, create another one. A link works for 7 days.

### 12. Join as the member

Open the link in a **private window** of your browser. Choose a username, enter an email address and type a password twice, then select **Create account**.

**You see** Discover with movies.

**If it goes wrong:** in a normal window of the same browser, the new member's sign-in replaces yours as admin. Nothing is lost: sign out and sign in as admin again.

### 13. Request a movie

:::caution
Take a movie you really want, that is already released and that Radarr doesn't have yet. As soon as you approve the request, Radarr looks for it and hands what it finds to your download client.
:::

In the private window, open a movie and select **Request movie**.

**You see** "Waiting for approval".

### 14. Approve it

Go back to the window where you are the admin, open the **Inbox**, and select **Approve** beside the movie.

**You see** "Approved:" with the title. A few seconds later the movie is in Radarr: monitored, with your quality profile and root folder. Radarr starts looking for it at once. The member sees **Coming** (before 0.17.0 **Searching**) under **Requests**.

**If it goes wrong:** a request that Radarr refuses comes back to the **Inbox** under **Fix**, with the reason. If the movie stands in Radarr but nothing gets downloaded, see [Approved, but nothing arrives](/troubleshooting/#approved-but-nothing-arrives).

## Where to go next

- **Protect your admin account:** turn on two-step verification under **Settings → Security**. It is the last open point of the checklist in the Inbox.
- **Use Starr as admin and member:** link your member profile, also under **Settings → Security**. You can then switch to the member view without a second sign-in.
- **Show what is there:** connect [Jellyfin or Emby](/jellyfin-and-emby/). [Services and versions](/services/) lists everything you can connect.
- **Offer series:** [Movies and series](/movies-and-series/) adds Sonarr.
- **Invite the others:** [Members and requests](/members/) covers invitations, quotas and the Inbox.
- **Create accounts for them:** Starr can manage [accounts on your servers](/accounts/), once you let it.
- **Offer music:** [Music](/music/) goes from MusicBrainz and Lidarr to the first album, or [without Lidarr](/music-without-lidarr/).
- **Offer podcasts:** [Podcasts](/podcasts/) uses Audiobookshelf.
- **Get told:** set up [email, Discord or a webhook](/notifications/).
- **Know what Starr does with your keys:** [What Starr touches](/what-starr-touches/) says what it reads and writes, and what it never deletes.
- **Let people in from outside:** put a [reverse proxy with HTTPS](/reverse-proxy/) in front first.
- **Keep it safe:** [back up](/backups/) the whole folder `config`.
- **Stay up to date:** [update](/updates/) when you choose to, and go back if you have to.
- **Something else is wrong?** [Troubleshooting](/troubleshooting/) is sorted by what you see.
- **Change a setting:** [Configuration](/configuration/) lists every environment variable.
