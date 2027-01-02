---
title: Build your own adapter
description: From nothing to a first delivered album in about 15 minutes, with a sample adapter and a program that checks yours.
---

:::caution[Experimental, from 0.17.0]
The interface may change between versions of Starr. Its version number, now `2`, says so: it goes up when something changes that an adapter relies on. Let yours stop when it reads another number, as the sample does, and look here for what is new.
:::

An adapter is a program of yours that gets the albums members want from Starr, for [music without Lidarr](/music-without-lidarr/), and delivers their files. Starr asks nothing of it but a few HTTP calls and one folder, so you can write it in any language.

At the end of this page, a sample adapter has delivered an album from a folder on your computer, and you know which function to replace.

**Starr comes without any source of music.** Whoever writes an adapter and whoever runs it answer for where the files come from, and that they may use them.

## Before you begin

You need

- Starr 0.17.0 or newer with [music without Lidarr set up](/music-without-lidarr/#set-it-up),
- Python 3.9 or newer on the computer you try this on. `python3 --version` tells you,
- one album as files that you may use, such as a CD you ripped.

## 1. Get the two files

```sh
mkdir adapter
cd adapter
curl -O https://raw.githubusercontent.com/bitoxo/starr/main/examples/adapter/adapter.py
curl -O https://raw.githubusercontent.com/bitoxo/starr/main/examples/adapter/check.py
```

`adapter.py` is the sample, `check.py` the program that checks adapters. Both need nothing but Python. If your Starr is older than the newest release, put its version in place of `main`, such as `v0.17.0`.

## 2. Let the check run

```sh
python3 check.py -- python3 adapter.py
```

This needs no Starr: `check.py` plays it, starts the sample and makes up albums for it. It takes about a minute.

**You see** a list of parts such as "A new album" and "A restart in the middle", each with `right`, and at the end "All right. Starr can work with this adapter."

## 3. Prepare the folders

```sh
mkdir -p incoming "music/Radiohead/OK Computer"
```

Take the artist and the title of your own album instead, and copy its files into the folder. The sample delivers from `music` and puts what it delivers into `incoming`.

## 4. Create a key

1. In Starr, open **Services**. Under **Get and sort music**, find **Services you run**. It is there once Starr is the [source of music](/music-without-lidarr/#set-it-up).
2. Select **Connect your own service**, give it a name, and confirm.
3. Save the key in a file `key.txt` in the folder `adapter`.

## 5. Start the adapter

Take the address at which you open Starr:

```sh
export ADAPTER_STARR_URL=http://192.168.1.10:7979
export ADAPTER_KEY_FILE=key.txt
export ADAPTER_MUSIC=music
export ADAPTER_INCOMING=incoming
python3 adapter.py
```

**You see** "Starr knows this adapter as" and the name you gave it. In Starr, the service is **Connected**.

**If it goes wrong:** "Calling Starr again" with a reason means that the address doesn't lead to Starr. "Starr doesn't accept the key" means that the key wasn't copied whole, or was replaced since.

## 6. Order the album

Request the album in Starr, and approve it if it waits for that. The sample looks at the list once a minute.

**You see** the artist, the title and "delivered" in the terminal. In `incoming` is a folder named with a number, the `id` of the order. It holds the files and an empty file `.done`. In Starr, the request says that the album is waiting for your music server.

**If it goes wrong:** "not found" means that the names of the two folders in `music` are not those in Starr. The sample finds only a folder with the same letters and digits: capitals, spaces and punctuation don't matter, everything else does. It doesn't find `OK Computer (Deluxe)` for "OK Computer", or `Bjork` for "Björk". Correct the names, then [start the album over](/music-without-lidarr/#call-starrs-api), or revoke the request and request it again. By itself it comes back 1, 3, 7, 14 and 30 days after it was wanted, then every month.

Stop the adapter with Ctrl+C.

## Get it into your library

An adapter only delivers. The files still have to get from `incoming` into your music library.

**With Starr's sorter:** [the sorter](/sorter/) is a container of its own that takes over after `delivered`. It writes the tags, names the files and puts the album into your music folder. Both need the same incoming folder, so let `ADAPTER_INCOMING` be the one the sorter has. The files need names with number and title, such as `01 - Airbag.flac`, or tags.

**Without it:** the files need [their tags](/music-without-lidarr/#tag-your-files) already. Let `ADAPTER_INCOMING` be a new folder inside your music library. The album then stays there, in the folder with its number.

Either way, let the music server scan. Starr then shows the album as available.

## Make it yours

Replace the function `bring` in `adapter.py`. It gets the order and an empty folder, puts the files there, and returns a name for what it brought, or `None` if it found nothing:

```python
def bring(order, folder, tried, progress):
    ...
```

- `order` has what Starr says about the album, as in [Get your albums](/own-service/#get-your-albums).
- `tried` names what you brought before for this album. Bring something else. After an admin's "Try again", if you find nothing else, `bring` is called once more with an empty `tried`: the files may be right by now.
- Call `progress` with a number from 0 to 1 now and then, at least once a day, or the next service gets the album. If Starr doesn't want the album any more, that call ends the function.
- If something goes wrong, raise an exception. Admins read its text, and the adapter tries again 15 minutes later.

The rest of the file talks to Starr. It waits while Starr is away, survives a restart in the middle, and reports each step.

To write one in another language, read `adapter.py` as a pattern, and [Connect a service you run](/own-service/) for every call and field.

### The rules for the folder

- Write only to `incoming/<id>/`, and only while you have that order. Everything else in the incoming folder belongs to others, such as `own`, where the admin puts files.
- Empty the folder before you begin. Something may be left from before a restart.
- Make `.done` when all files are there, and report `delivered` after that.
- From then on leave the folder alone. The same goes when Starr answers `withdrawn`. If you had reported `downloading` or `importing`, the sorter [clears what is left](/sorter/#what-your-services-leave-behind) later; without it, nothing does.

## Check yours

`check.py` starts any program. What stands after `--` is the command:

```sh
python3 check.py --album "Radiohead/OK Computer" -- ./my-adapter
```

`--album` names an album your adapter really finds. Your adapter then brings it several times. Without `--album`, `check.py` makes up albums and puts them into the folder in `ADAPTER_MUSIC`, which only an adapter like the sample reads.

Your program finds the address, the key and the folder in the same variables as the sample: `ADAPTER_STARR_URL`, `ADAPTER_KEY` and `ADAPTER_INCOMING`. If it calls them something else, write a small script that passes them on.

| Part | What it looks at |
| --- | --- |
| `new` | A new album is delivered into the right folder, with `.done` last. |
| `nothing` | An album nobody has is reported as `not_found`. |
| `withdrawn` | It stops when an order is withdrawn while it loads. |
| `wrong-album` | When the album comes back as wrong, it doesn't bring the same files again. |
| `pages` | It reads on when there are more albums than fit in one answer. |
| `429` | It waits when Starr asks for fewer calls. |
| `away` | It survives when Starr is away, and no report is lost. |
| `restart` | After a restart in the middle, it finishes the album, with whole files. |
| `names` | Names with quotes, slashes, `..` or 300 characters do no harm. |

In every part it also looks for calls Starr refuses, and for files where they don't belong. `WRONG` is what would go wrong with Starr too. A `hint` is only advice.

- `--only restart` runs a single part.
- `--verbose` shows what your program prints.
- `--wait 600` gives a slow adapter 10 minutes between two reports, instead of 150 seconds.
- The exit code is 0 if nothing is wrong and 1 if something is, so you can run it in your CI.

If your adapter runs in a container, give the check a fixed port and an empty folder:

```sh
mkdir check-incoming
python3 check.py --port 8099 --incoming check-incoming --album "Radiohead/OK Computer" -- \
  docker run --rm --init --network host --user "$(id -u):$(id -g)" \
  -v "$PWD/check-incoming:/incoming" -e ADAPTER_INCOMING=/incoming \
  -e ADAPTER_STARR_URL -e ADAPTER_KEY my-adapter
```

This is for Linux. With Docker Desktop, leave out `--network host` and set `-e ADAPTER_STARR_URL=http://host.docker.internal:8099`.

## Let it run for good

The sample needs no image of its own. This part goes under `services:` in the `compose.yaml` of Starr, and fits the [example with the sorter](https://github.com/bitoxo/starr/blob/main/compose.sort.example.yaml):

```yaml
  my-adapter:
    image: python:3-alpine
    command: python3 -u /adapter/adapter.py
    init: true
    user: "1000:1000"   # the same as the sorter, which has to move the files
    environment:
      - ADAPTER_STARR_URL=http://starr:7979
      - ADAPTER_KEY_FILE=/adapter/key.txt
      - ADAPTER_INCOMING=/incoming
      - ADAPTER_MUSIC=/my-music
      - ADAPTER_STATE=/adapter/state.json
    volumes:
      - ./adapter:/adapter
      - ./incoming:/incoming   # the same folder as at the sorter
      - /path/to/my/files:/my-music:ro
    restart: unless-stopped
```

Create `adapter` and `incoming` yourself, with the user under `user:` as the owner. Docker would make them as `root`. That user also needs to read your own files and `key.txt`, which is the key of the adapter and not that of the sorter.
