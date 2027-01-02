---
title: Web and worker as two containers
description: Why to split Starr into two containers, how to start that way, and how to switch over and back without losing the keys.
---

Starr normally runs as one container. You can split it into two from the same image: **web** answers browsers, **worker** talks to your services. This page says how to start with two, and how to switch an existing Starr over and back.

## Why

Starr stores the API keys of your services encrypted. In one container, the program that is open to the internet can also open them. In two, only the worker holds the key file for that, `secret.key`, and the worker has no open port.

If somebody breaks into the web container, they still get the database, the two-step verification secrets of the admins and the read tokens for catalogs such as TMDB, but not the API keys of Radarr, Jellyfin and the others. They could still point a service at another address in the database, so the worker sends its key there. Members type their passwords into the web container, so somebody who controls it can read those too. The split makes a break-in harder to use; it doesn't make it harmless.

It is worth it if Starr is open to the internet and creates accounts on your media servers. At home, one container is fine.

It costs a second container and two more folders to back up.

:::caution[Not with a folder of your Mac]
With Docker Desktop for Mac, don't let two containers share a folder such as `./config`. It can damage the database: the log says "database disk image is malformed", or entries are missing without any message. Use one container, or put `config` into [a Docker volume](#docker-desktop-for-mac).
:::

## Start with two containers right away

If you have no Starr yet, take [`compose.split.example.yaml`](https://github.com/bitoxo/starr/blob/main/compose.split.example.yaml), save it as `compose.yaml` and enter your address in both places. The file expects a [reverse proxy](/reverse-proxy/) on the same machine; without one, change it as [described below](#4-replace-the-compose-file). Create the folders as the comment at its top says, run `docker compose up -d` and go on with [the setup token](/quick-start/#4-copy-the-setup-token), which is in the log of `starr-web`. Then read [what is different](#what-is-different-now) with two containers.

## Switch from one container to two

You need the Compose setup from the [quick start](/quick-start/). Run everything in the folder with `compose.yaml`.

:::caution
The two key files must move with their content. If a container doesn't find its key, it makes a new one, and Starr can't read the stored API keys any more. Nothing is lost as long as you still have the old files, so don't delete any.
:::

### 1. Make a backup

Follow [Make a backup](/backups/#make-a-backup).

### 2. Stop and remove the single container

```sh
docker compose down
```

Do this **before** you change `compose.yaml`: afterwards Compose no longer knows the old container, and it would go on running beside the new ones. The data in `config` stays.

### 3. Give each key its own folder

```sh
mkdir worker-key web-key &&
sudo mv config/secret.key worker-key/ &&
sudo mv config/web.key web-key/ &&
sudo chown --reference=config worker-key web-key
```

The last line gives the new folders the same owner as `config`. If the folders exist already, look into them before you go on: there may be a key in them.

### 4. Replace the Compose file

Keep the old one for the way back. Run this once only:

```sh
mv -n compose.yaml compose.single.yaml
```

Save this as `compose.yaml`. Use the version you ran before, and your own address:

```yaml
services:
  starr-web:
    image: ghcr.io/bitoxo/starr:0.16.0
    container_name: starr-web
    command: ["web"]
    user: "1000:1000"
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_BEHIND_PROXY=true
      - STARR_WEB_KEY_FILE=/web-key/web.key
    volumes:
      - ./config:/config
      - ./web-key:/web-key
    ports:
      - "127.0.0.1:7979:7979"
    restart: unless-stopped

  starr-worker:
    image: ghcr.io/bitoxo/starr:0.16.0
    container_name: starr-worker
    command: ["worker"]
    user: "1000:1000"
    depends_on:
      starr-web:
        condition: service_healthy
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_SECRET_KEY_FILE=/worker-key/secret.key
      - STARR_WEB_KEY_FILE=/web-key/web.key
    volumes:
      - ./config:/config
      - ./worker-key:/worker-key
      - ./web-key:/web-key:ro
    healthcheck:
      disable: true
    restart: unless-stopped
```

- This file expects a [reverse proxy](/reverse-proxy/) on the same machine. Without one, use your address with `http://` in both places, remove `STARR_BEHIND_PROXY`, and write `"7979:7979"` under `ports:`.
- A proxy in Docker now reaches Starr as `http://starr-web:7979`. Move Traefik's labels to `starr-web`.
- Variables you added yourself go into **both** containers.
- The worker has no health check because it has no port to ask.

### 5. Start both

```sh
docker compose up -d
```

Wait a few seconds, then:

```sh
docker logs starr-web
docker logs starr-worker
```

**You see** "Starr started" in both logs. Sign in, open **Services** and check one of your services: it answers without asking for its key.

**If it goes wrong:** a line "created the secret key file", or a service that wants its key again, means that a key file is not where step 3 puts it. Run `docker compose down`, move the old file there in place of the new one, and start again. Don't type the API keys again before you have looked.

### What is different now

- The setup token and everything about sign-in are in the log of `starr-web`; jobs and your services are in that of `starr-worker`.
- Commands go to the web container: `docker exec starr-web starr admin recover admin`.
- A [backup](/backups/#make-a-backup) needs the folders `worker-key` and `web-key` too.
- [The sorter](/sorter/#with-two-containers), if you run it, talks to `starr-web`.
- Always update both together, to the same version. The database is changed only once.
- Only one worker runs jobs at a time. A second one on the same folder does no harm: it waits, and takes over within about 15 seconds when the first stops, or a little over a minute after a crash.
- Keep backups that contain `secret.key` out of `config`, because the web container can read everything in there.

## Docker Desktop for Mac

SQLite, the database in Starr, relies on file locks to keep two programs from writing at the same time. Docker Desktop shares the folders of your Mac with its containers in a way that loses some of these locks: two programs can both hold the same one. We saw this with Docker Desktop 4.97 and its default file sharing, VirtioFS. In our tests, one container on such a folder kept its data intact as long as nothing else opened the database, and so did two containers on a Docker volume, which lies inside Docker's own Linux system. We haven't tested Docker Desktop for Windows.

If you already run two containers on such a folder, begin with steps 1 and 2. Then either [switch back to one container](#switch-back-to-one-container), which is simpler, or go on and move `config` into a volume.

If you are switching from one container, do [steps 1 to 4 above](#switch-from-one-container-to-two) first, without the line `sudo chown`, which macOS doesn't understand. If you have no Starr yet, run only `docker volume create starr-config` and do step 4.

1. Stop and remove both containers:

   ```sh
   docker compose down
   ```

2. Check the database, which macOS can do without installing anything:

   ```sh
   test -s config/starr.db && sqlite3 config/starr.db "PRAGMA integrity_check"
   ```

   **You see** `ok`. That doesn't prove that no entry is missing.

   **If it goes wrong:** after "unable to open database file", put `sudo` before `sqlite3`. Any other answer means that the database is damaged, and moving doesn't repair it. Rename `config` to `config-damaged`, unpack an older [backup](/backups/) in another place, and put its folder `config` here instead. Then check again.

3. Copy the folder into a new volume:

   ```sh
   docker volume create starr-config &&
   docker run --rm --user 0 --entrypoint sh \
     -v "$PWD/config:/from:ro" -v starr-config:/to \
     ghcr.io/bitoxo/starr:0.16.0 \
     -c '[ -z "$(ls -A /to)" ] || { echo "The volume is not empty."; exit 1; }
         cp -R /from/. /to/ && chown -R 1000:1000 /to && echo Copied.'
   ```

   **You see** `Copied.`

4. In `compose.yaml`, replace `./config:/config` with `starr-config:/config` in **both** containers, and add this at the end of the file, not indented:

   ```yaml
   volumes:
     starr-config:
       external: true
   ```

5. Run `docker compose up -d` and sign in. Your members and settings are there, and `starr-web` shows no `SETUP TOKEN`. Then rename the old folder, so that nobody starts Starr on it: `mv config config-old`.

From now on, commands on other pages that name the folder `config` don't reach the data. For a backup, copy the volume into a folder:

```sh
docker compose stop &&
mkdir -m 700 config-copy &&
docker cp starr-web:/config/. config-copy/
docker compose start
```

If one line shows an error, the copy is missing or incomplete. Keep `config-copy` together with `worker-key`, `web-key` and `compose.yaml`, and move it away before the next backup.

- **To restore it**, run `docker compose down` and `docker volume rm starr-config`, which deletes what Starr has now. Rename the copy to `config` and repeat steps 3 and 5.
- **To go back to one container**, make such a copy, run `docker compose down`, rename the copy to `config`, and then follow the next section.

## Switch back to one container

### 1. Stop both and put the files back

[Make a backup](/backups/#make-a-backup) first. Then:

```sh
docker compose down
sudo mv worker-key/secret.key config/ &&
sudo mv web-key/web.key config/ &&
mv compose.yaml compose.split.yaml &&
mv compose.single.yaml compose.yaml
```

### 2. Set the version

Compare `image:` in `compose.yaml` with the one in `compose.split.yaml`. If you updated in the meantime, the old file still names the old version: write the newer number into it. Otherwise an older Starr would start on a newer database.

Settings you changed since the split are only in `compose.split.yaml`. Take them over too.

### 3. Start it

```sh
docker compose up -d
```

**You see** "Starr started" in `docker logs starr`, and your services answer as before. Then you can remove the empty folders `worker-key` and `web-key`.
