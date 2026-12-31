---
title: Updates and rollback
description: How to update Starr, what happens to the database, and how to go back one release or further.
---

Starr doesn't update itself. You fetch a new image, and at its first start Starr brings the database up to date.

## Update

### 1. Read what changes

The [changelog](https://github.com/bitoxo/starr/blob/main/CHANGELOG.md) says for each release what an admin has to know, and what to expect when going back. Your own version is under **System → About**.

### 2. Make a backup

See [Make a backup](/backups/#make-a-backup). Starr copies its database before it changes it, but not the key files.

### 3. Get the new version

If `compose.yaml` names a full number, such as `0.15.0`, change it to the new one. With [two containers](/two-containers/), change it for both, and for the [sorter](/sorter/) if you run it. Then, in the same folder:

```sh
docker compose pull
docker compose up -d
```

### 4. Check it

```sh
docker logs starr
```

With two containers, look at `starr-web` and `starr-worker`.

**You see** "Starr started" with the new version. Then sign in and look at

- **System → About**: the new version,
- **Media stack → Services**: every service answers,
- the **Inbox**: nothing under **Fix** that wasn't there before.

A browser tab that was open during the update needs a reload.

You may skip releases: Starr makes up for all changes to the database in one go. To [go back](#go-back-further), you then need the copy from before the update.

## What happens to the database

If the new release changes the database, Starr first copies it to `config/backups`, then changes it, then starts. The log says "database backed up before migration" with the name of the copy, such as `starr-20261227T101500Z-pre-20261224214526.db`: the time (UTC) and the first change that followed, not the version.

- The copy needs as much free space as the database.
- Starr keeps five copies. The oldest goes first; from 0.17.0 on, if there are several from before the same change, the oldest of those.
- If the log ends with an error instead of "Starr started", the container starts again and again. Your data is still there: go back to the old version as below, and [report it](https://github.com/bitoxo/starr/issues). Before you try the update again, make a backup and move the copy out of `config/backups`: up to 0.16.0, Starr makes only one copy per change, and would keep the old one instead of saving the present state. From 0.17.0 on, it saves the present state again if anything has changed since.

## Go back one release

Put the number of the release before into `compose.yaml`, for example `0.15.0` after an update to `0.16.0`, and run:

```sh
docker compose up -d
```

That is all. The database stays as it is, and nothing you did since the update is lost. A release only adds to the database, so the one before can still work with it. For every release, a test starts the one before on the newer database and signs in. What only the newer one knows is out of sight until you update again.

- **From 0.17.0 back to 0.16.0, if music uses Starr instead of Lidarr:** first [go back to Lidarr](/leaving-lidarr/#go-back) and move the open albums there. 0.16.0 doesn't know music without Lidarr: it takes no music requests, and open albums seem to be searched for without end. If you are on 0.16.0 already, update again, or choose Lidarr as the source of music there; the open albums wait until you update.
- **If music has used Starr before,** the log of 0.16.0 can say that the secret key doesn't match, even if you went back to Lidarr first. The key is fine: leave `secret.key` as it is.
- With `latest` in the file there is no way back: write the number.
- "One release" means the entry directly below in the changelog, even if only the last number differs.
- Check afterwards as after an update.

## Go back further

An older release may start on the newer database, but nobody has tested it. The safe way is the copy of the database from before the update.

:::danger
This throws away everything that happened in Starr since that update: new members, requests, passwords and settings. Radarr, Jellyfin and the others keep what they have, and Starr no longer knows about it. Make a [backup](/backups/#make-a-backup) of the present state first.
:::

### 1. Find the copy

```sh
sudo ls -l config/backups
```

Take the one with the time of the update you want to undo. It fits the version you ran **before** that update.

### 2. Put it in place

Replace the name with that of your copy. It stands in this block twice:

```sh
docker compose down
sudo test -s config/backups/starr-20261227T101500Z-pre-20261224214526.db &&
mkdir aside && sudo mv config/starr.db* config/backups aside/ &&
sudo cp -p aside/backups/starr-20261227T101500Z-pre-20261224214526.db config/starr.db
```

This moves the present database and the folder `backups` to `aside`, and puts the copy in place of the database.

- `backups` goes too because of releases up to 0.16.0: they make only one copy per change to the database. If the old ones were still there at the next update, they would not save the state Starr has by then. From 0.17.0 on, Starr saves it either way.
- If it says that `aside` exists, use another name in its place. Look first whether `config/starr.db` is there: if not, an earlier try has put your database into `aside`.

Leave `secret.key` and `web.key` where they are.

### 3. Start the old version

Put the number of the version you ran before the update into `compose.yaml`, then:

```sh
docker compose up -d
```

Then go through [the checks after a restore](/backups/#5-check-it): they apply here too. Keep the folder `aside` until you are sure.

To undo the step back, put the database from `aside` in place again. What happened since the step back is then in `aside-old`:

```sh
docker compose down
mkdir aside-old && sudo mv config/starr.db* aside-old/ &&
sudo mv aside/starr.db* config/
```

Then write the newer version into `compose.yaml` and run `docker compose up -d`.

If the copy you need is gone, use a [backup of your own](/backups/#restore) from that time.
