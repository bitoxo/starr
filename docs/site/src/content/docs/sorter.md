---
title: Let Starr sort the files
description: Run Starr's sorter in a container of its own, so that delivered albums get their tags and names and land in your music folder.
---

:::caution[Experimental, from 0.17.0]
The sorter can change in any release until this page says otherwise. Have a backup of your music before you let any program write to it.
:::

If you have [music without Lidarr](/music-without-lidarr/), a [service you run](/own-service/) can bring albums. The sorter does the rest: it finds out which edition the files are, writes the tags, gives the files their names and puts the album into your music folder. Then Starr has your [music server scan](/music-without-lidarr/#scans-on-your-music-server) and sees the album there.

It is the same image as Starr, started as `starr sort`. It has its own container, so the part of Starr that is open to your network can't touch your music.

It takes what your services deliver, and [files you put there yourself](#sort-files-of-your-own).

## Set it up

You need [music without Lidarr](/music-without-lidarr/#set-it-up) and three folders:

| Folder | In the container | What it is for |
| --- | --- | --- |
| Incoming | `/incoming` | Your services put albums here, and you do in its folder `own`. Services need the same folder. |
| Music | `/music` | What your music server reads. |
| Bin | `/music-bin` | For files that [others replace](#old-music-in-the-way), or that [aren't right](#the-files-arent-right), kept for 30 days. **Not inside the music folder**, or your music server shows it. |

None of them may lie inside another.

### 1. Create its key

Starr has to run for this. If you begin with the example from step 2 and have no Starr yet, put your address into `STARR_PUBLIC_URL` and create the folders as its first lines say. Then start Starr alone with `docker compose up -d starr`, and set it up.

With [Starr as the source](/music-without-lidarr/#set-it-up) of music, open **Services**. Under **Get and sort music**, find **Sorter** and select **Set up the sorter**. Confirm with **Create key**, and with your password if Starr asks for it. Starr shows the key once. You can pause or remove the sorter in the same place, or give it a new key.

Save the key in a file `sorter.key` beside your `compose.yaml`. The user the sorter runs as must be able to read it, and nobody else should.

**From the moment the key exists, everything delivered waits for the sorter.** If you don't run it, remove it.

### 2. Add the container

Take the parts for `starr-sort`, `networks` and `secrets` from [`compose.sort.example.yaml`](https://github.com/bitoxo/starr/blob/main/compose.sort.example.yaml) into your `compose.yaml`. Put your folders in, and add `networks: [default, sorting]` to Starr's own container; with two containers it is [a little different](#with-two-containers).

- Use the same version for Starr and the sorter, and update both together.
- `user:` is the user all files will belong to. It must be allowed to write to all three folders, and your services must run as the same user, or in a way that lets it move and delete their files.
- Everybody can read what the sorter puts into the music folder, so your music server may run as another user. It needs no right to write there.

Create `incoming` and `music-bin` yourself, with that user as the owner. Docker would make them as `root`.

### 3. Set up the folders, once

```sh
docker compose run --rm starr-sort sort --set-up
```

**You see** "The folders are set up."

This puts a folder `.starr-sort` into the music folder, `starr-bin` into the bin, and `own` and `.starr-returned` into the incoming folder. By them the sorter knows that your disks are really mounted. If one is missing one day, it stops instead of filling an empty folder. So run this only while everything is mounted.

**If it goes wrong:** "bind source path does not exist" with `sorter.key` at the end means that the key file is missing. The set-up doesn't use the key, but Compose starts no container of the sorter without the file. Take step 1 first.

### 4. Start it

```sh
docker compose up -d
docker logs starr-sort
```

**You see** "sorter started" and "connected to Starr" in the log, and the sorter as **Running** under **Sorter**.

**If it goes wrong:** the last line of the log says what to change. See [when it doesn't start](#when-it-doesnt-start).

### With two containers

If you run [web and worker as two containers](/two-containers/), the sorter talks to **`starr-web`**: only that one answers calls, and the worker has no port. Take the sorter's parts from the example as in step 2. This is what differs:

```yaml
services:
  starr-web:
    # everything else as before
    networks: [default, sorting]

  starr-sort:
    # everything else as in the example
    depends_on:
      - starr-web
    environment:
      - STARR_SORT_URL=http://starr-web:7979
      - STARR_SORT_KEY_FILE=/run/secrets/sorter_key
```

`starr-worker` stays as it is. Neither of the two needs the incoming folder, the music folder or the bin.

### On a NAS or a network share

Mount the share on the host first, then give its folders to the sorter. With the share at `/mnt/nas`:

```yaml
    volumes:
      - /mnt/nas/incoming:/incoming
      - /mnt/nas/music:/music
      - /mnt/nas/music-bin:/music-bin
```

**`/config` never goes on a share.** Starr's database needs [a local disk](/install/#what-starr-needs).

**Which folders belong together:**

- **The music folder has to be one file system.** The sorter prepares an album in `.starr-sort` inside it and then only renames it, so that your music server never sees half a file. If an artist's folder is a share of its own, mounted inside the music folder, that fails.
- **The incoming folder can be anywhere**, also on a local disk. The sorter always copies from there.
- **The bin can be anywhere too.** With the three lines above, old files are copied into it and then deleted, even if all three are on the same share: Linux doesn't rename from one mount to another. That takes longer over a network, but works. To avoid it, mount the folder above them once, and name the folders with [`STARR_SORT_INCOMING`, `STARR_SORT_MUSIC` and `STARR_SORT_BIN`](/configuration/#the-sorter). The sorter then sees everything in that folder.

**How much space it needs:** the delivered files stay until their copies are in place, so for a while the album is there twice. Before it begins, the sorter looks whether there is room

- in the music folder for the new album and 1 GB more,
- if it replaces old files and has to copy them into the bin: there for the old album and 1 GB more. If bin and music share one disk, it asks for room for both albums.

If there isn't, the album waits, and the sorter [says so](#when-the-sorter-needs-you). What is in the bin or was sent back takes its room for 30 days.

**Rights:** the user under `user:` must be allowed to write to all three folders on the share too. The sorter never changes the owner or the rights of a file.

- With SMB, the options of the mount on the host say whom the files belong to, for example `uid=1000,gid=1000` for `user: "1000:1000"`.
- With NFS, the NAS decides by the number of the user. Give the folders to that number there.

Mount the share before Docker starts the sorter. If it isn't mounted, the sorter [stops and says so](#when-the-sorter-needs-you) instead of writing to the empty folder.

### If a firewall limits port 7979

Docker has a chain for rules of your own, `DOCKER-USER`. A rule there that lets only some addresses reach port 7979 can also shut out the sorter, although it doesn't use the published port: [the rules see the port of the container](https://docs.docker.com/engine/network/firewall-iptables/#match-the-original-ip-and-ports-for-requests), which is 7979 too. Whether traffic between two containers in one network passes these rules depends on the host: on Linux, [`bridge-nf-call-iptables`](https://docs.kernel.org/networking/ip-sysctl.html) decides it.

**You notice it** in the log of the sorter: "no answer from Starr; trying again until there is one", and never "connected to Starr". In Starr, the sorter is **Not used yet** or **Silent**.

**What helps:** limit the rule to the interface that leads to your network, with `-i`, as in [Docker's examples](https://docs.docker.com/engine/network/firewall-iptables/#restrict-external-connections-to-containers). Or put a rule before it that accepts traffic from the network `sorting`. We haven't tried this on every kind of host. The same goes for your own services in containers.

## What it does with an album

1. A service puts the files into `incoming/<id>/`, adds an empty file `.done` and reports `delivered`. How that works is described in [Connect a service you run](/own-service/#where-the-files-go).
2. The sorter waits until nothing in the folder has changed for 10 seconds.
3. It compares the files with the editions of the album at MusicBrainz, which it gets from Starr: IDs in the tags, titles, track numbers and lengths.
4. It writes the tags into copies, reads them back, and moves the finished copies into the music folder:

   ```text
   Artist/Album (Year)/01 - Title.flac
   Artist/Album (Year)/2-01 - Title.flac    with several discs
   ```

5. It reports to Starr and empties the folder in `incoming`.

It sorts FLAC, MP3, M4A, Ogg Vorbis and Opus. A `cover.jpg` or `cover.png` comes along. If there is none, Starr gets the album's cover from the Cover Art Archive; without one there either, the album goes on without a cover. A cover that came with the files always counts more. Other files, such as a booklet, a log or a second cover, stay in `incoming/<id>/`, and the sorter names them in its report. It takes `.done` away, so it doesn't look at that folder again; delete the rest when you like.

If only some tracks came, the sorter puts those in place and tells Starr which are missing. The rest can come later.

### How it decides

If the files leave a choice, the sorter makes it by fixed rules. The same files always get the same answer:

- **Several editions fit equally well:** it takes the one that lacks the fewest tracks, then an official one, then the earliest. It does so too if Starr doesn't have all editions of the album.
- **Some files belong to no edition:** it takes the edition most of them fit, if that is complete then or at least three quarters of the files fit. The others stay in `incoming`.
- **A track came twice:** it takes the file with the right length, then the quality you chose for music, then the better one. The other stays in `incoming`.
- **The files have no titles:** number, order and length together are enough if they fit exactly one edition.
- **It isn't right:** a track is much too short or too long, the files name another artist or album, or say too little. Then they [go back to your service](#it-goes-back-to-your-service). If another service brings the same length for less than half of the tracks, the sorter believes the files and not MusicBrainz, unless they may be cut off. With M4A, Ogg Vorbis and Opus it can't tell that of a short file.
- **You chose an edition for the album before:** that one counts more than any rule.

Starr remembers each of these decisions with its reasons, and what the files were before they got their tags, also when the request has long ended. Open an album under **Requests**: it says in a sentence what was decided last. **History and details** shows why: what came from which service and what it was compared with, and every step, with each answer an admin gave and who gave it. An album that left no choice says nothing. In the list, a small pair of scales marks albums where Starr decided something that counts, **Filter → Music** shows only those under **Decided by Starr**, and the end of the Inbox says how many albums it was this week. None of it waits for you. With [Starr's API](/music-without-lidarr/#call-starrs-api), it is under `deliveries` in `GET /api/v1/admin/requests/<id>`. Members don't see any of it.

### Old music in the way

Sometimes a service delivers an album of which your music folder has another edition, or the same one already. The sorter then replaces the old files without asking, but only where nothing is lost:

- The new album is complete and has every recording the old files have, by the MusicBrainz IDs in the old files, at the same length and with as many channels. If the new files name other recordings, or name none and could be others, that is not certain enough.
- No track gets clearly worse, and lossless files never go for lossy ones. For the same edition, at least one track has to get better.
- Members keep their stars, play counts and playlist entries on **every** music server you use for music in Starr. The table shows when that is so.
- You had no word on this album: you didn't put files back, choose its edition, call the files wrong or not good enough, or start the album over.

| Your music server | The old files go without a question if |
| --- | --- |
| Navidrome | the new files have the same names, or are the same edition |
| Jellyfin | the new files have the same names |
| Emby | the new files have the same names, and the same artist, album, title, disc and number in their tags |

The folder and the ending are part of the name. So MP3 files only go for FLAC files by themselves if Navidrome is your only music server and both are the same edition. Emby keeps to what the tags said when it first saw a file, so for files Starr has sorted, those from before count too.

Only FLAC and MP3 albums on one disc, no compilations, were tested. With everything else, the old files don't go by themselves. Starr can't see music servers you didn't connect for music, nor settings that make Navidrome forget files or tell them apart in another way.

The old files go into the bin for 30 days, and you can [put them back](#take-it-back).

If the old files can't go, but are a complete edition themselves, they stay, unless you had a word on the album that calls for others. The request is settled with them, and your services stop looking for the album. The new files go to `incoming/.starr-returned` for 30 days. If you want them after all, [take them](#take-it-back).

The same goes for a delivery whose album became available before the sorter got to it, because your music server showed the old files. It is still sorted by these rules. If it can't be used, it goes back, but nobody searches for the album again.

In all other cases, [the sorter asks you](#it-asks-you) about another edition. It also asks if the old files have no MusicBrainz IDs, if you changed the new ones, and after a restart in the middle of an album. If it is the same edition then, the old files stay without a question, and the new ones lie in `incoming` until you delete them.

Starr remembers which of these it was, and why, like [its other decisions](#how-it-decides).

### How many tracks Starr expects

After that Starr expects as many tracks as **this edition** has, not as many as the usual one: 10 of 10 are the whole album even if most releases have 11, and 13 of 18 are not. While the sorter says that tracks are missing, the album stays open, whatever else your music server shows. So bring the rest through the sorter too, or select **Mark arrived**.

You can stop or restart the sorter at any time. It finishes the album it works on, or does it again after the next start. If Starr doesn't answer, it keeps trying.

### What your services leave behind

If an album is no longer wanted while a service loads it, or the service gives up, half of it can stay in `incoming/<id>/`. Twice a day, the sorter moves such folders to `incoming/.starr-returned`, and deletes them 30 days later. It does so only if

- a service you still have reported `downloading` or `importing` for the album,
- no service has the album now or may still go on with it,
- the sorter never had the album itself: what it left in a folder, or asked you about, stays,
- the album was first requested after you added this sorter,
- and nothing in the folder has changed for a day.

If you sent back what the sorter asked you about, or kept the old files instead, and nobody waits for the album any more, no service gets the folder again. Then it goes the same way, also after a day without a change. Only files that had been in `.starr-returned` before stay.

It never does this with your files in `incoming/own`. While the sorter is paused, everything stays. What it doesn't clear, you can delete yourself once nobody waits for the album any more.

## Sort files of your own

For any open album you can bring the files yourself. They need no MusicBrainz tags, but names with number and title, such as `01 - Airbag.flac`.

1. Open the request and select **Use my files** at the album. It names the folder, with the number of the album, and has the command for step 3 to copy. If the album asks you something, the **Inbox** has it too. For many albums at once, the [export](/music-without-lidarr/#work-through-open-albums) has the numbers in its last column, `order_id`.
2. Make a folder with that number in `incoming/own`, for example `incoming/own/42`, and copy the files into it. The sorter's user must be allowed to write there.
3. When all of them are there, make the mark:

   ```sh
   touch incoming/own/42/.done
   ```

The sorter then takes the album over, even if one of your services has been asked for it. If a service is already loading the album, your folder waits until the files of both are there, and then yours count. If nobody waits for the album, your folder stays as it is.

If they turn out to be the wrong files, they stay where they are, and the **Inbox** asks you about the album. If you delete the folder `42`, the sorter takes what a service has delivered meanwhile; if there is nothing, your services get the album again after an hour. If the sorter was restarted in between, it no longer knows that, and the album waits for you. As long as the folder is there and marked, the sorter comes back to it, also after you started the album over.

**No file of yours in `incoming/own` is ever moved away or deleted**, except those that are in your music folder afterwards. When only the mark is left, the sorter removes the folder. **Don't put your files directly into `incoming/42`:** that folder is for your services. The sorter sorts it only once a service has reported it, and may take it for [something a service left behind](#what-your-services-leave-behind) and delete it 30 days later.

A folder with any other name stays untouched, whatever is in it. Starr doesn't guess which album it may be.

**Neither the page nor the Inbox shows such folders**, only the sorter's log, at its start and twice a day:

```sh
docker logs starr-sort 2>&1 | grep -E "not named after an order|nothing to do for"
```

The first kind isn't named after the number of an album. The second is finished, but nobody waits for the album, or it isn't with the sorter. The log names each folder once, ten to a line, and says how many new ones there are. With more than 100 of a kind, the others follow the next time. A restart begins again with the first. A folder with a number but without `.done` isn't named.

## What it never does

- **It never takes files that don't fit.** What it decides follows [fixed rules](#how-it-decides). Where they aren't enough, the files go back to your service, or stay and you hear about it.
- It never overwrites or deletes music you have. It replaces it only [where nothing is lost](#old-music-in-the-way), when you [agree to it](#replace-old-files), or when you said that the files [aren't right](#the-files-arent-right). The old files are in the bin for 30 days then. To an album that is there already it only adds missing tracks, and a cover if there is none. If you have all of it, new files that you brought yourself stay in `incoming`.
- It never renames or tags the rest of your collection.
- It never talks to the internet, only to Starr.
- It leaves folders in `incoming` alone that are not named after an order it may take, except [what your services leave behind](#what-your-services-leave-behind). The log [names them](#sort-files-of-your-own).

## When an album needs you

Where Starr has a suggestion that moves nothing in your music folder, the album is a line in the **Inbox** under "Starr isn't sure about …", with what is wrong, for example a missing track, and the suggestion. All lines are ticked, and one button accepts them together. The arrow opens the other answers, the editions and **Why?**. You can undo it for 10 seconds; only then does the sorter act.

Everything else stands under **Only you know**, one by one: old files in the way, and files you brought yourself. What only a change outside of Starr can solve stands under **Stuck**.

The same question stands at the album when you open the request, also if the album is there already and the sorter asks about other files for it.

| Button | What it does |
| --- | --- |
| **Take as is** | The files are sorted as they are, as the [edition](#choose-the-edition) Starr suggests or another one you choose. With old files in the way, the new ones [replace them](#replace-old-files); you see the list first. |
| **Use my files** | Names the folder for [files of your own](#sort-files-of-your-own), and how the sorter learns that they are there. |
| **Get it again** | What came isn't right: it goes back, and [your services search again](#the-files-arent-right). Not for files you brought yourself. If the album is there and nobody looks for better files, the button is **Send it back**, and nobody searches. |

Where old files are in the way, the answers are **Take the new ones** and **Keep the old ones**, and you can still get the album again. If you keep them, they are right for Starr, and nobody searches for others.

Only the answers that work for the question are there. Before your files would move, Starr names them and asks once more. All other answers in the Inbox, and **Keep the old ones**, **Get it again** and **Send it back** in the request too, can be undone for 10 seconds. The code is under **Why?** → **Technical details** as the sorter's message, and in its log, `docker logs starr-sort`.

After you have changed something in `incoming/<id>/` or `incoming/own/<id>/`, delete the file `.done` there and make it again: `touch incoming/<id>/.done`. The sorter then tries once more, and these files stay where they are if they still aren't right. It also tries again after a restart, twice a day, and when you select **Try again** in the Inbox.

To do it by hand, tag the files yourself, put them into your music folder and delete the folder in `incoming`.

### It asks you

This happens in three cases:

- with files you put there or changed yourself. After a restart in the middle of an album, the sorter also takes those of a service for changed ones;
- with old music in the way that [may not go by itself](#old-music-in-the-way) and is no complete edition;
- when all your services had their turn and nothing they brought could be used. Then the sorter gets out the best of what it had sent back, and asks whether you want it as it is.

| Code | What it means | What you can do |
| --- | --- | --- |
| `not_all_fit` | No edition has enough of the files. | [Choose the edition](#choose-the-edition), or take out what doesn't belong to the album. |
| `too_little` | The files have hardly any tags, and their names say too little, like `audio_1.flac`. | [Choose the edition](#choose-the-edition), or name the files by number and title (`01 - Title.flac`). |
| `other_length` | A file is much shorter or longer than its track. The message names the file and both lengths. | Listen to it. [Choose the edition](#choose-the-edition) if it is right. |
| `other_names` | The files name another artist or another album. | [Choose the edition](#choose-the-edition) if it is the right album after all. |
| `other_edition` | The music folder has another edition of this album. | Keep yours, or [replace it](#replace-old-files). |
| `unknown_files` | There is music without MusicBrainz IDs where the album belongs. | Tag those files, move them away, or [replace them](#replace-old-files). |

If you don't want what your services brought, select **Get it again**, or start the album over [with the API](/music-without-lidarr/#call-starrs-api): they search again. If old music is in the way of what they bring, the sorter asks you each time. While it asks, nobody searches for the album.

### It can't sort them

| Code | What it means | What you can do |
| --- | --- | --- |
| `no_editions` | MusicBrainz has no edition of the album with its tracks. | Add one there, or sort the album by hand. |
| `no_files` | Reported as delivered, but for an hour there was no finished folder. The Inbox has one entry under **Stuck** for all such albums. | Check that your service and the sorter have the same incoming folder, and that the service makes `.done`. Then select **Try again** in the Inbox. |
| `too_much` | More than 1,000 audio files, 5,000 files in all, 100 GB, or folders more than four deep. | Take out what doesn't belong to it. |
| `unreadable` | Starr can't read a file, for example because of its format or size. | Replace or remove it. |
| `library_unreadable` | A file of this album in your music folder can't be read. | Look at that file. The sorter doesn't touch it. |
| `name_taken` | A file with that name is there already and is no part of the album. | Rename it or move it away. |
| `tagging_failed` | The tags could not be written, or not read back. | Try another file, or tag it yourself. |
| `wrong_album`, `incomplete` | Files you put there or changed yourself are another album, are damaged, or hold no music Starr can sort. | Replace them, or delete the folder. |

**Faults of the set-up mend themselves once the cause is gone:** the sorter looks for a missing folder every 30 seconds, and after another fault, such as a full disk, it tries again within 30 minutes. `POST /api/v1/admin/sorting/retry` with `{}` has it do so at once with the albums that wait for it. With `{ "acquisitionId": 12 }` it tries one album again, whatever the reason was.

### The files aren't right

You can say so while the album is open and also once it is there: open the album under **Requests**, select **Change something** and then **Wrong album** or **Poor quality**. Before you confirm, the page says what happens to the files and what can be lost. It offers only what works for the album right now.

A signed-in admin can also do it [with the API](/music-without-lidarr/#call-starrs-api). Begin with `GET /api/v1/admin/requests/<request>`: under `files` it has the `run` of the album's files. That word stands for the files as they are now, so nothing you say is ever done to others. For an album that was sorted before this version, there is no `run`: leave it out.

| Call | What it does |
| --- | --- |
| `POST /api/v1/admin/acquisitions/<id>/wrong-album` with `{ "run": "…" }` | It is another album. The files go to the bin at once, and those they replaced return. |
| The same with `{ "reason": "poor", "run": "…" }` | It is the right album, but you want better files. The ones you have stay until those are there. |
| `POST /api/v1/admin/acquisitions/<id>/put-back` with `{ "run": "…" }` | [Takes the last change back](#take-it-back). |

**Wrong files:**

- The request is open again, and the service that brought the album gets it once more and hears why. Members see that it is wanted again, but get no message, now or when the right one arrives.
- Only files the sorter put there move. Yours stay, also if they are in the same folder.
- If the sorter [asks you](#it-asks-you) about a delivery, select **Get it again**, or leave `run` out and send the number of the delivery instead, `{ "delivery": 3 }`. It goes back, and the files you have stay. The number is in the question, under `delivery`. If the sorter no longer asks about that delivery, or you brought the files yourself, the answer is `acquisitions.outdated` and nothing happens.
- Without `run` no file in your music folder moves. Then what your music server still shows of the wrong album doesn't count until other files were delivered and sorted, and the server shows other files than before. If Starr has the [server scan](/music-without-lidarr/#scans-on-your-music-server) after the new files are in place, what it shows from then on counts.
- Where Starr doesn't know of such a scan, it tells other files by how long the tracks last together. If the new ones last as long as the wrong ones, Starr can't tell them apart. It also misses them if the report that they are in place comes more than ten minutes after your music server showed them. In both cases, an hour after that report, the Inbox says that the album isn't recognised. Then look at the music server, and select **Mark arrived** if the right album is there.

**Files that aren't good enough:**

- The album stays available, and a service looks for it again.
- New files take the place of the old ones only if they have every track of their edition and every track you have now, and aren't clearly of lower quality. Otherwise they go back to the service. If other files than the sorter's are in the album's folder, it asks you first.
- If you change your mind, select **Stop looking** under **Change something** (**Mark arrived** if it isn't available yet: that also tells the members), or call `POST /api/v1/admin/wishlist/<id>/arrived`. The search then ends.

Either way, **the same files are not taken for this album again**, whichever service brings them and whatever their names and tags are. They go back at once. What the sorter itself sent back as another album, or because too little of it fitted, is refused like that for 30 days. This is never applied to files you put there yourself.

If wrong files are still in your music folder, for example because you said it without `run`, they carry the tags of the right album by now, and the sorter takes them for it. Then you see:

| Code | What it means | What you can do |
| --- | --- | --- |
| `already_there` | Another album was brought before, or you took a delivery that was set aside, and the music folder has all of the new tracks already. | If those are the wrong ones, [replace them](#replace-old-files), or remove the album there and make `.done` again. If they are right, select **Mark arrived**. |

### Take it back

What the sorter did last with an album can be undone for 29 days, as long as the bin has the old files. In the request, **Put back the files from before** stands under **Change something**, with the last day on which it works. With the API it is `put-back` with `{ "run": "…" }`. The files in the bin return, and those the sorter put there go into the bin. From then on the returned files are right for Starr: it stops looking for the album, unless you only undo [the choice of another edition](#it-is-another-edition). If the album wasn't available, it is now, and everyone who asked for it gets a message. The same call undoes that again.

The sorter can also take a delivery it sent back, or set aside because [your old files stay](#old-music-in-the-way), as it is: under **Change something**, each such delivery is a choice of its own, or `POST …/put-back` with `{ "delivery": 3 }`. The number is under `deliveries` at the request. That works for four weeks, if some of the files fit an edition. In the place of old files that are complete, only another complete album can go, of at most 100 files. If they are gone or others by now, or can't be sorted, they stay where they are. If the album's folder has files the sorter put there, add their `run`: they go to the bin for it. If the old files are from before Starr, the sorter shows you [the list](#replace-old-files) first.

- **The answer comes before the files move.** The sorter does it after what it is doing right now. The album says so until then, and the history of the request keeps who said what and when. In the API it is under `corrections`: `done`, or `refused` with a `code`. If it is refused, no file has moved.
- **Some things can be lost.** The page says so before you confirm; only the API's answer says how much. It lists them under `lost` for each music server: stars, play counts and playlist entries that members gave the files that go. Starr can't bring them back.
- A normal scan is enough for your music server to see returned files. Starr asks for it.
- The bin keeps its copy of what returned until its 30 days are over, so the files take their room twice for a while.

| Code | What it means |
| --- | --- |
| `acquisitions.outdated` | The files have changed since you looked. Look again. |
| `acquisitions.files_in_use` | The sorter has a delivery of this album or asks you about one, or a service is loading it. Try again when that is done. |
| `acquisitions.correction_open` | It hasn't done yet what you said before. |
| `acquisitions.nothing_to_put_back` | Nothing is in the bin for it, or not for much longer. |
| `acquisitions.cannot_take` | The delivery is too old, or nothing of it fits, or it isn't complete and your old files are. |
| `changed` | The files are not as the sorter noted them. Somebody may have changed or moved one of them. |
| `gone` | The sorter finds no files that are surely the right ones: they are gone from the bin, or it doesn't know those in the folder as its own. |
| `name_taken` | Another file in the album's folder has the name of one that would return. |

### It is another edition

The album is right, but the sorter took it for the wrong edition: a standard album instead of the anniversary one, for example. You can say which one it is. The same audio then gets the names and tags of that edition. Nothing is fetched, and the request stays as it is.

Open the album under **Requests** and select **Change something → Wrong edition**. Only the sorter has your files, so it is asked first which editions they can be, and you choose from its answer. For each one you see what would be missing, what would go to the bin and what members may lose. It answers after what it is doing right now; with an album of many editions that can take minutes, and you can close the page meanwhile.

With the API:

| Call | What it does |
| --- | --- |
| `POST /api/v1/admin/acquisitions/<id>/editions` with `{ "run": "…" }` | Asks the sorter. It only looks. |
| `GET /api/v1/admin/acquisitions/<id>/editions` | The answer, once `state` is `known`: up to ten editions, how many tracks each has, for how many there is a file, which are missing and which files would go. |
| `POST /api/v1/admin/acquisitions/<id>/edition` with `{ "run": "…", "edition": "…" }` | Chooses one by its `edition.id`. |

- **Files that are no track of it go to the bin**, not away. If you choose yet another edition that has them, they return, as long as the bin has them (`until`).
- **Files the sorter had set aside come in** if they are a track of it. It copies them from where they lie.
- **Missing tracks stay missing.** The album then shows as "11 of 12", and no service looks for the rest. For that, say that the files [aren't good enough](#the-files-arent-right).
- Later deliveries of the album are compared with the edition you chose.
- To undo it, [take it back](#take-it-back). The old names and tags return. A search for better files goes on. If you say later that the album is wrong, these files stay in the bin, and what was there before them returns, as long as the bin has all of it.
- If anything would come out differently than you were shown, because a file or MusicBrainz changed, nothing moves and you are asked to look again (`changed`).
- For the time in between, the files take their room three times: in the folder, as copies, and then in the bin.

**What your members may lose** is under `lost` with each edition, for each music server. Files keep their names if number and title stay the same.

| Server | Lost when a file gets another name | Lost when a title, number or disc changes |
| --- | --- | --- |
| Navidrome | stars, play counts, playlist entries; the album's star if all files do | – |
| Jellyfin | playlist entries; stars and play counts if the title or number changes too | – |
| Emby | playlist entries | stars and play counts, and possibly the album's star |

Files that go lose all of theirs. If you take the choice back, most of it returns with the old files.

| Code | What it means |
| --- | --- |
| `acquisitions.edition_not_offered` | The sorter didn't name this edition for the files as they are now. Ask it again. |
| `acquisitions.edition_already_there` | The files are this edition. |
| `acquisitions.no_sorter` | Starr has no sorter that could do it. |
| `own_files` | There is music in the album's folder that the sorter didn't put there. It can't say what that is, so it changes none of the names. Move your files away, or sort the album by hand. |
| `no_editions` | MusicBrainz has no edition of the album with its tracks. |

The sorter has to be at least as new as Starr for this. An older one doesn't answer, and moves nothing.

### Choose the edition

When it isn't clear which edition the files are, the sorter names up to ten that come into question: how many tracks each has, how many of your files fit, which tracks would be missing and which files left over. Select **Take as is**: Starr suggests one, and you can choose another. The sorter then goes on by itself; you don't need to make `.done` again.

- The sorter takes the edition as you say. Tracks you have no file for are missing, and the album stays wanted until they are there. Files that are no track of it stay in `incoming`.
- If the album is there already and the files are your own, only tracks it lacks are added.
- If you change the files, or start the album over, the sorter decides anew and asks again if it has to.
- For later deliveries of the album, the edition you chose counts more than any other. Enough of the files still have to fit it.

A signed-in admin can also do it [with the API](/music-without-lidarr/#call-starrs-api):

| Call | What it does |
| --- | --- |
| `GET /api/v1/admin/acquisitions/<id>/sorting` | Shows the `question`: its `id`, the `candidates`, and under `replacement` the old files in the way. |
| `PUT /api/v1/admin/acquisitions/<id>/sorting/edition` with `{ "question": "…", "edition": "…" }` | Chooses a candidate by its `edition.id`. |
| `POST /api/v1/admin/acquisitions/<id>/sorting/replace` with `{ "question": "…" }` | Lets the sorter replace the files that the question lists. |
| `POST /api/v1/admin/sorting/answers` with `{ "answers": [ … ] }` | Answers for several albums [at once](#several-answers-at-once). |

`<id>` is the number of the album, as in the name of its folder. If the answer is `sorting.outdated`, the sorter asks something else by now: look at the question again.

### Several answers at once

With the API, one call answers for up to 200 albums. Each answer is one of these:

| Answer | What it does |
| --- | --- |
| `{ "answer": "take", "acquisitionId": 12, "question": "…", "edition": "…" }` | Takes the files as this edition, one of the `candidates`. |
| `{ "answer": "again", "acquisitionId": 13, "delivery": 3 }` | It is another album: [back to your service](#it-goes-back-to-your-service). |
| `{ "answer": "keep_old", "acquisitionId": 14, "question": "…" }` | Your old files stay instead of the new ones. |

The reply says for each album whether the answer was `taken`, came too late (`outdated`), or is `impossible` and why. One that fails holds up no other. Replacing old files isn't among them: that can't be undone here.

The answers count after 10 seconds, also if you close the page or restart Starr. Until then, `DELETE /api/v1/admin/sorting/answers/<id>` with the `undo.id` from the reply takes all of them back. Later it says `sorting.too_late`. If the question changes within that time, nothing comes of the answer, and you are asked again.

**If you keep the old files,** they are right for Starr from then on, complete or not: the album is available, everyone who asked for it gets a message, and nobody searches for better files. Once the new files have been at rest for a day, the sorter puts them into `incoming/.starr-returned` for 30 days. Files you put there yourself stay where they are, and so do new files that had been in `.starr-returned` before.

### Replace old files

With `other_edition`, `unknown_files` and `already_there`, old files are in the way. If the new files have every track of their edition, the sorter offers to replace the old ones and names each file that would go. If you agree with **Take as is** → **Replace old files**, it puts them into the bin and the new ones in their place.

- **Look at the list.** It has the music in the album's folder, but for files of other albums, and the cover. Everything else in the folder stays.
- **Stars and play counts can get lost.** Navidrome can take the new files for another album if the old ones have no MusicBrainz IDs, or if the format changes, for example from MP3 to FLAC. The new album then has no stars and no play counts. Emby can lose the album's favorite when the format changes. Your music server does that, and Starr can't bring them back.
- Your word counts once, and for exactly the files on the list. If one of them has changed, is gone, or there is another one, the sorter replaces nothing and shows you the new list. It is the same if the new files change or are delivered again. If somebody saves an old file while the sorter is moving them, that file stays, and so does a new one of the same name, in `incoming`. The sorter's report names it. A file you add to the folder while the old ones are being moved stays there too, next to the new album.
- You can still change your mind and start the album over while the sorter prepares the new files. It asks Starr one last time when they are ready, right before it begins to move the old ones; after that it is too late. If it is interrupted, it finishes what it has begun after the restart. If it had not moved a file yet, it moves none and asks Starr anew.
- The old files lie in the bin under `starr-bin`, in a folder with the date, for 30 days. To get them back, [take it back](#take-it-back).
- If the new files lack a track, or more than 1,000 old files are in the way, there is no offer. Then only moving them by hand helps.

This isn't for getting a better version of an album you have. For that, say that the files [aren't good enough](#the-files-arent-right).

### It goes back to your service

The service then hears why, and brings something else. You have nothing to do.

| Code | What it means |
| --- | --- |
| `wrong_album` | The files say that they are another album or name another artist, fit no edition well enough, or don't say what they are. |
| `incomplete` | A track is much too short or too long, files are damaged, or there is no music in the folder that Starr can sort. |

It can also be that you [didn't want](#the-files-arent-right) these files before, or that they are no better than those you have.

The service gets a second try, then the next one has its turn. If the last one fails too, [the sorter asks you](#it-asks-you) about the best of what had come, once. It doesn't ask about damaged files, files of which not one belongs to the album, or what is older than four weeks. It also doesn't if you have a part of the album already, or while a service is silent and may still bring it.

Only what a service delivered goes back. What was returned lies in `incoming/.starr-returned` for 30 days and is then deleted, like [what a service left behind](#what-your-services-leave-behind).

## When the sorter needs you

If the disk is full, a folder isn't mounted or can't be written to, no album is at fault. Then **Sorter** under **Services** shows **Needs attention**, with the reason, and the Inbox has an entry. The same happens if files keep changing although `.done` is there. It tries again by itself, after one minute at first and every 30 minutes later.

### When it is stopped

A running sorter calls Starr at least once a minute. After 10 minutes without a call the block **Sorter** shows **Silent**, with the time of its last call. While albums wait for it, the Inbox says **"The sorter no longer calls"**. A restart or an update takes less time and isn't told.

Start the container again with `docker compose up -d`. The entry goes away with the next call, and the sorter goes on where it stopped. If it ends again by itself, see below.

### When it doesn't start

It writes one line that says why and ends with a code:

| Exit code | What to check |
| --- | --- |
| 2 | A variable is missing or wrong. All of them are in the [list of settings](/configuration/#the-sorter). |
| 3 | Starr doesn't accept the key, or it belongs to a service that brings albums. |
| 4 | A folder is missing, isn't mounted, lies inside another, can't be written to, or was never set up. |
| 5 | Starr and the sorter are not the same version, or `STARR_SORT_URL` leads somewhere else. |

If you start a second sorter on the same folders by mistake, it waits until the first one ends. Some network shares can't lock folders; the log says so at the start. Then nothing keeps two sorters apart, and both could work on the same album. So make sure that there is only one.

## Going back

Select **Remove** in the block **Sorter** and stop its container. What waited for it is then with the service that delivered it, and files count as delivered in place again. The music stays as it is. Once the container is gone, you can delete `.starr-sort` in the music folder, and the bin.
