---
title: Install with Docker
description: Compose or docker run, which image tag to pin, who must own the folder, what Starr needs, and how to build the image yourself.
---

The [quick start](/quick-start/) takes you from an empty folder to a running Starr with one Compose file. This page is for everything it leaves out: the choice of tag, `docker run`, the owner of the folder on other kinds of hosts, and building the image yourself.

## What Starr needs

- **Docker** on a 64-bit machine, x86 (`amd64`) or ARM (`arm64`). There are no other packages.
- **A folder on a local disk** for `/config`. Not a network share (NFS, SMB): the database needs working file locks and can break without them.
- **A name or address of its own.** Starr can't run under a path such as `example.com/starr`.

One folder belongs to one Starr. Don't start a second one on the same folder, except as [web and worker](/two-containers/). On a Mac, those two need [a Docker volume](/two-containers/#docker-desktop-for-mac) instead of a folder.

## Which image tag

The image is `ghcr.io/bitoxo/starr`.

| Tag | What you get |
|---|---|
| `0.16.0` | This release, until you change the number |
| `0.16` | The newest `0.16.x` whenever you pull |
| `latest` | The newest release whenever you pull |

Pin the full number if you want to decide when to update, and if something updates your containers by itself. Starr is younger than 1.0, and each release may change the database. With a number in the file you also know what to [go back to](/updates/#go-back-one-release).

Releases to try out ahead of time, such as `0.6.0-rc.1`, have only their full number as a tag. `latest` never points at one.

## Docker Compose

Take the [Compose file of the quick start](/quick-start/#2-save-the-compose-file) and put the number in place of `latest`:

```yaml
    image: ghcr.io/bitoxo/starr:0.16.0
```

To change a setting, add its variable under `environment:` and run `docker compose up -d`. `docker compose restart` does not read the changed file. All variables are in the [configuration](/configuration/).

To use another port, change only the number on the left, here `8080`, and the port in `STARR_PUBLIC_URL`:

```yaml
    ports:
      - "8080:7979"
```

Leave `STARR_PORT` alone: the health check built into the image always asks port 7979.

## docker run

Without Compose, replace `192.168.1.10` with the address of your machine and run:

```sh
mkdir -p starr/config
cd starr
sudo chown 1000:1000 config
docker run -d --name starr \
  --user 1000:1000 \
  -e STARR_PUBLIC_URL=http://192.168.1.10:7979 \
  -v "$PWD/config:/config" \
  -p 7979:7979 \
  --restart unless-stopped \
  ghcr.io/bitoxo/starr:0.16.0
```

Then go on with [the setup token](/quick-start/#4-copy-the-setup-token).

:::caution
Don't leave out `-v`. Starr starts without it too, but Docker then keeps the data in a nameless volume. The next container you create starts empty.
:::

To change a setting or the version, remove the container with `docker stop starr && docker rm starr`. Then go to the folder `starr` and run the command from `docker run` on again, with the change. Everything Starr stores is in `config` and stays. If Starr then asks for a setup token, you were in another folder: remove the container and start it from the right one.

The other pages use Compose. Without it, `docker stop starr` and `docker start starr` take the place of `docker compose stop` and `start`, and a backup has no `compose.yaml`: leave that name out of the commands and keep your `docker run` command with the backup. In place of `docker compose down` and `up -d`, remove the container and run it again as above.

## Who must own the folder

Starr runs as user 1000, not as root, and must be able to write to the folder. Create it before the first start: if it is missing, Docker creates it as root, and Starr doesn't start, with [Error: loading the secret key](/troubleshooting/#error-loading-the-secret-key).

### Docker on a normal machine

```sh
sudo chown 1000:1000 config
```

To let Starr run as another user, give the folder to that user and name the same numbers in the Compose file, for example `user: "1001:1001"`. Starr does not read `PUID` and `PGID`.

### Docker inside an unprivileged LXC container

If the folder lies inside the LXC container, use the command above, inside the container.

If it is mounted from the host (Proxmox: a bind mount), the owner must be right as seen from the host. With the default mapping, user 1000 in the container is user 101000 on the host. Run this **on the host**, with your own path:

```sh
chown 101000:101000 /tank/starr/config
```

### Rootless Docker

Rootless Docker shifts the numbers as well: user 1000 in a container is another user on your machine. Let a container set the owner, then you don't have to work it out. In the folder that holds `config`:

```sh
docker run --rm --user 0 --entrypoint chown \
  -v "$PWD/config:/config" \
  ghcr.io/bitoxo/starr:0.16.0 1000:1000 /config
```

On your machine the folder then belongs to a high number: the start of your range in `/etc/subuid` plus 999.

### Docker with `userns-remap`

Here root in the container has no rights to your folder, so the command above fails. Set the owner yourself: the start of the range of `dockremap` in `/etc/subuid` plus 1000. If the line reads `dockremap:231072:65536`:

```sh
sudo chown 232072:232072 config
```

## Build the image yourself

You need `git`, Docker with BuildKit, and several GB of free space for the build.

```sh
git clone https://github.com/bitoxo/starr.git starr-source &&
cd starr-source &&
git checkout v0.16.0 &&
docker build -t starr:0.16.0 .
```

Keep your folder `config` out of `starr-source`: the build copies what lies there, keys included.

Leave out `git checkout` to build what is not released yet. Such a build calls itself by the last release's number, so name the commit when you report a bug. It may also change the database in a way that no release knows: try it on a [copy](/backups/#before-you-try-out-a-copy), not on your only folder.

Use your image in the Compose file with `image: starr:0.16.0`. `docker builder prune` frees the space of the build afterwards; it also removes what Docker kept from other builds.

## Next

- Let people in from outside: [Reverse proxy and HTTPS](/reverse-proxy/).
- Members will have accounts on your media servers: consider [two containers](/two-containers/).
- Before you rely on it: [Backups and restore](/backups/).
