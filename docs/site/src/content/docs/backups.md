---
title: Backups and restore
description: What to back up and why the key files matter, how to make a backup, and how to restore it, step by step.
---

Everything Starr knows is in the folder `config`. This page makes a copy of it that you can rely on, and brings Starr back from that copy, on the same machine or another one.

## What is in the folder

| File or folder | What it is | In the backup? |
|---|---|---|
| `starr.db` | The database: accounts, members, requests, settings, plays | **Yes** |
| `starr.db-wal`, `starr.db-shm` | The latest changes, while Starr runs | With `starr.db`, or not at all |
| `secret.key` | Opens the stored API keys and passwords of your services | **Yes** |
| `web.key` | Opens the admins' two-step verification and the tokens for TMDB and other catalogs | **Yes** |
| `backups/` | Copies of the database that Starr makes before an update | Useful |
| `cache/` | Posters and covers; Starr fetches them again | No |
| `imports/` | Files members uploaded and haven't imported yet | No |
| `audio-tmp/` | Temporary files of the sound analysis | No |

The file `starr.db.migrate.lock` is always empty and doesn't matter. With [two containers](/two-containers/) the key files are in `worker-key` and `web-key` instead.

:::caution
A database without its key files is only half a backup. See [what is lost without them](#without-the-key-files).
:::

Not in there: your movies and music, and the accounts on your media servers. They belong to the services, which need backups of their own.

## The automatic copies are not a backup

Before an update changes the database, Starr copies it to `config/backups` and keeps five copies. They help you [go back after an update](/updates/#go-back-further). They don't replace a backup:

- Starr makes them only when an update changes the database, not every day,
- they don't contain the key files,
- they are on the same disk.

## Make a backup

Run this in the folder with `compose.yaml`. Starr is down for a few seconds:

```sh
docker compose stop &&
(umask 077; sudo tar -cz --exclude=config/cache --exclude=config/imports \
  --exclude=config/audio-tmp \
  config compose.yaml > "starr-$(date +%F-%H%M).tar.gz")
docker compose start
```

If `docker compose stop` fails, no archive is made: solve that first.

With two containers, write `config worker-key web-key compose.yaml` in place of `config compose.yaml`. If your settings are in a file `.env`, add that too.

Look into the archive before you rely on it:

```sh
tar -tzf "$(ls -t starr-*.tar.gz | head -n 1)"
```

**You see** `config/starr.db`, `config/secret.key`, `config/web.key` and `compose.yaml` in the list.

Stopping matters: Starr writes to several files at once, and a copy of `starr.db` alone, taken while it runs, can be out of date or broken.

### Without stopping Starr

:::caution[Not with Docker Desktop for Mac]
If `config` is a folder of your Mac, [stop Starr](#make-a-backup) for every backup. When `sqlite3` on the Mac opens the database while Starr runs, Starr can answer every change with an error until you restart it, the copy can lack the newest entries, and the database can be damaged. The reason is [the same as with two containers](/two-containers/#docker-desktop-for-mac).
:::

This needs the program `sqlite3` on your machine (Debian and Ubuntu: `sudo apt install sqlite3`). It makes a clean copy of the database while Starr runs:

```sh
mkdir -p -m 700 backup && sudo rm -f backup/starr.db &&
sudo sqlite3 config/starr.db ".backup 'backup/starr.db'" &&
sudo cp -p config/secret.key config/web.key compose.yaml backup/ &&
(umask 077; sudo tar -cz backup > "starr-online-$(date +%F-%H%M).tar.gz")
```

With two containers, write `worker-key/secret.key web-key/web.key` in place of `config/secret.key config/web.key`.

If one line fails, no archive is made. Look into it all the same, as above: here the four files are in a folder `backup`, not `config`. To restore, see [An archive made without stopping](#an-archive-made-without-stopping).

A snapshot of the file system (ZFS, Btrfs, LVM) works too, if it takes the whole folder at one moment.

## Copy it off the machine

A backup on the same disk goes with the disk. Copy it elsewhere, for example with `scp`, with your own user, address and folder:

```sh
scp starr-*.tar.gz you@192.168.1.20:backups/
```

The archive opens the API keys of all your services. Treat it like a password: don't put it in a shared folder, and encrypt it before it goes to a storage provider.

## Restore

Try this once before you need it, but read [the note about copies](#before-you-try-out-a-copy) first.

### 1. Stop the old Starr and put its folder aside

If the old one still exists, run this in its folder. If there is a `starr-old` already, choose another name:

```sh
docker compose down
cd ..
mv starr starr-old
```

If the old machine is broken, keep it off the network when it comes back, until you have run `docker compose down` there: its Starr starts by itself and would work on the same services as the restored one.

Don't delete the old folder until the restored Starr works: it may hold something newer than your backup, the key files, and the backups you made in it.

### 2. Unpack the backup into a new, empty folder

Replace the path with that of your archive:

```sh
mkdir starr && cd starr &&
sudo tar -xzpf ../starr-old/starr-2026-12-27-1200.tar.gz --numeric-owner
```

`sudo` and `--numeric-owner` keep the owner of the files; without them Starr may not be able to read its keys.

### 3. Check the Compose file

If the path under `volumes:` is a full one, such as `/srv/starr/config`, it must lead to the new folder. `./config` fits by itself.

Look at `image:` in `compose.yaml`. It should name the version that made the backup, or a newer one. With `latest`, you get the newest release, and Starr brings the database up to date at the start.

### 4. Start it

```sh
docker compose up -d
docker logs starr
```

**You see** "Starr started" and no `SETUP TOKEN`. A setup token means that Starr found no database: stop it and look whether `config/starr.db` is where it belongs. With two containers, look at `docker logs starr-web`.

### 5. Check it

Sign in with the password from the time of the backup. Open **Media stack → Services**: your services answer without asking for their keys. Posters appear again as somebody looks at them.

Starr now has the state of the backup and knows nothing of what came later:

- **Requests, members and passwords** since then are missing or old again. What Radarr and the others already have stays there.
- **People you have shut out since are back.** Suspend or delete again every member, and every admin, you suspended or deleted after the backup.
- **Members who were waiting for their deletion** when the backup was made: if you had restored one since, select **Restore** and then **Reactivate** again at once. Otherwise Starr can delete the accounts it created for them on your media servers when their time is up.
- **Changes to accounts on your media servers** are planned from the old state. If the **Inbox** asks you to approve some, compare the members first.

### Restore only the database

For a `starr.db` made with `sqlite3`, while the key files in `config` are still the ones that belong to it. For a copy from `config/backups`, follow [Go back further](/updates/#go-back-further) instead.

In the folder with `compose.yaml`, with the path of your file in both places:

```sh
docker compose down
sudo test -s backup/starr.db &&
mkdir aside && sudo mv config/starr.db* aside/ &&
sudo cp backup/starr.db config/starr.db &&
sudo chown --reference=config config/starr.db &&
sudo chmod 600 config/starr.db &&
docker compose up -d
```

- The third line moves **all** files that begin with `starr.db`. An old `starr.db-wal` beside another database can break it.
- If it says that `aside` exists, use another name in its place. Look first whether `config/starr.db` is there: if not, an earlier try has put your database into `aside`.

### An archive made without stopping

To restore a `starr-online-….tar.gz` into a new folder, do step 1 above, then this in place of step 2, with the path of your archive and the owner that [fits your Docker](/install/#who-must-own-the-folder):

```sh
mkdir starr && cd starr &&
sudo tar -xzpf ../starr-old/starr-online-2026-12-27-1200.tar.gz --numeric-owner &&
mkdir config &&
sudo mv backup/starr.db backup/secret.key backup/web.key config/ &&
sudo mv backup/compose.yaml . &&
sudo chmod 600 config/* &&
sudo chown -R 1000:1000 config
```

With two containers, move the keys to `worker-key` and `web-key` instead, and give those folders to the same owner. Then go on with step 3.

### Without the key files

If you have the database but not the keys, Starr can't open what was encrypted with them. Members, passwords, requests and settings are all there.

- **Without `secret.key`** Starr starts with a new key, and every service asks for its API key or password again. Enter them under **Media stack → Services**. The password of your mail server and the addresses of webhooks and Discord must be entered again too.
- **Without `web.key`** the tokens for TMDB and other catalogs must be entered again. If an admin uses two-step verification, Starr doesn't start at all, and the log says "web.key does not match the key that sealed the stored TOTP secrets". If the file is really gone, turn two-step verification off for each admin who had it, here `admin`. With two containers, the service is `starr-web` instead of `starr`:

```sh
docker compose run --rm starr admin recover admin --reset-totp
```

It also prints a link to set a new password; the old one no longer works. Starr then starts by itself. If it writes to accounts on your media servers, that pauses until every admin has two-step verification again; the **Inbox** then offers to resume it.

If you find an old key file later, you can put it back in place of the new one, but only as long as you have not entered any keys again or set up two-step verification again: what you entered since fits only the new file. Keep that one too.

## Move to another machine

1. On the old machine, stop Starr for good with `docker compose down`. Then make the backup with only the `tar` command from [Make a backup](#make-a-backup), so that nothing changes after it. Don't start Starr there again.
2. Copy the archive to the new machine and restore it as above, from step 2 on.
3. If the address changes, change `STARR_PUBLIC_URL` in `compose.yaml` before the first start. Under the old one, Starr refuses the sign-in.
4. If Docker works differently there, for example rootless, give `config` to [the right owner](/install/#who-must-own-the-folder).
5. Check the addresses under **Media stack → Services**: container names such as `http://radarr:7878` work only if Radarr is in the same Docker network there too.
6. If a music server sends plays to Starr, or your proxy points at the old machine, change the address there.

## Before you try out a copy

A restored Starr is a full Starr: it knows your services and their keys, and works on them as soon as it starts. Two of them, one with an old state, would both send requests to Radarr and change accounts on your media servers.

To test a backup while the original runs on:

1. Unpack it into a folder with **another name**, such as `starr-copy`, not into a second folder called `starr`. Compose tells its projects apart by the name of the folder, and would replace the running Starr. If your `compose.yaml` has a line `name:` at the top, remove it in the copy for the same reason.
2. In the `compose.yaml` of the copy, look at `volumes:`. A full path such as `/srv/starr/config` still leads to the **original**: write `./config`.
3. Change `container_name` to `starr-copy`.
4. Cut the copy off from the network: remove `ports:` and `networks:` with the lines that belong to them, and add

```yaml
    network_mode: none
```

With two containers, do steps 2 to 4 for both, with two different names.

Start it with `docker compose up -d` and look at `docker logs starr-copy`: it should say "Starr started" and show no setup token. Afterwards, `docker compose down` in the folder of the copy removes it.
