#!/usr/bin/env python3
"""A sample adapter for Starr: delivers albums from a folder of your own files. EXPERIMENTAL.

It needs Python 3.9 or newer and no packages. How to try it, and how to make
it yours: https://bitoxo.github.io/starr/build-an-adapter/

Your part is the function `bring`. The rest talks to Starr.

    ADAPTER_STARR_URL  where Starr is, for example http://192.168.1.10:7979
    ADAPTER_KEY        the key from "Services you run"; or ADAPTER_KEY_FILE, a file with it
    ADAPTER_INCOMING   the folder in which Starr's side expects the albums
    ADAPTER_MUSIC      your own files, as Artist/Album/...
    ADAPTER_STATE      a file for what must outlast a restart (default: adapter-state.json)
    ADAPTER_EVERY      seconds between two looks at the list (default: 60)
"""

import http.client
import json
import os
import shutil
import sys
import time
import unicodedata
import urllib.error
import urllib.request
from pathlib import Path

VERSION = "sample 1"
INTERFACE = 2  # the version of Starr's interface this was written for


def setting(name, default=None):
    value = os.environ.get(name) or default
    if value is None:
        sys.exit(f"{name} is not set. The first lines of this file say what it is.")
    return value


def key():
    file = os.environ.get("ADAPTER_KEY_FILE")
    try:
        return Path(file).read_text().strip() if file else setting("ADAPTER_KEY")
    except OSError as error:
        sys.exit(f"The key can't be read: {error}")


API = setting("ADAPTER_STARR_URL").rstrip("/") + "/api/v1/acquisition"
KEY = key()
INCOMING = Path(setting("ADAPTER_INCOMING"))
MUSIC = Path(setting("ADAPTER_MUSIC"))
STATE = Path(setting("ADAPTER_STATE", "adapter-state.json"))
EVERY = float(setting("ADAPTER_EVERY", "60"))
READ_ALL_EVERY = 12 * 60 * 60  # what is gone from the list is only seen in the whole one
RETRY_AFTER = 15 * 60  # before another try, when something went wrong
AWAY = 5  # seconds between two calls while Starr doesn't answer


# ---------------------------------------------------------------------------
#  YOUR PART: replace this function.
# ---------------------------------------------------------------------------


def bring(order, folder, tried, progress):
    """Put the files of the album `order` into the empty `folder`.

    order      what Starr says about it: "artist", "title", "tracks", "quality", ...
               https://bitoxo.github.io/starr/own-service/#get-your-albums
    tried      what this function returned for the album before, and Starr wants
               something else. Empty after "Try again" if there is nothing else.
    progress   call it with a number from 0 to 1 now and then: at least once a
               day, and not for every block of a file (Starr takes 120 calls a
               minute). It ends this function if Starr doesn't want the album
               any more.

    Return a name for what you brought, or None if you found nothing. If
    something goes wrong, raise an exception: the album is tried again later.
    """
    for artist in folders(MUSIC):
        for album in folders(artist):
            name = f"{artist.name}/{album.name}"
            if not (same(artist.name, order["artist"]) and same(album.name, order["title"])):
                continue
            files = [f for f in sorted(album.rglob("*")) if f.is_file() and f.name[0] != "."]
            if name in tried or not files:
                continue
            for number, file in enumerate(files):
                progress(number / len(files))
                target = folder / file.relative_to(album)
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(file, target)
            return name
    return None


def folders(parent):
    return [f for f in sorted(parent.iterdir()) if f.is_dir() and f.name[0] != "."]


def same(a, b):
    """Only letters and digits count, since a folder can't be named "What / Why?"."""

    def plain(text):
        text = unicodedata.normalize("NFKC", text).casefold()
        return "".join(c for c in text if c.isalnum()) or text

    return plain(a) == plain(b)


def problem():
    """What the admin has to do before anything can work, or None."""
    for name, folder in (("music", MUSIC), ("incoming", INCOMING)):
        if not folder.is_dir():
            return f"The {name} folder isn't there. Is the disk mounted?"
    return None


# ---------------------------------------------------------------------------
#  Starr's part: this can stay as it is.
# ---------------------------------------------------------------------------


class Withdrawn(Exception):
    """The album isn't ours any more."""


class Refused(Exception):
    """Starr doesn't take a call, and says why in a code."""


def call(path, body=None):
    """Starr's answer. Waits as long as Starr is away or asks for fewer calls."""
    data = None if body is None else json.dumps(body).encode()
    headers = {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json"}
    request = urllib.request.Request(API + path, data, headers)
    while True:
        wait = AWAY
        try:
            with urllib.request.urlopen(request, timeout=30) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as error:
            why, code = error, code_of(error)
            if error.code == 429:
                seconds = error.headers.get("Retry-After", "")
                wait = int(seconds) if seconds.isdigit() else 60
            elif code == "auth.unauthenticated":
                sys.exit("Starr doesn't accept the key.")
            elif code and error.code < 500:
                raise Refused(code) from None
        except (OSError, http.client.HTTPException, ValueError) as error:
            why = error  # no connection, or an answer that isn't Starr's
        log(f"Calling Starr again in {wait} s: {why}")
        time.sleep(wait)


def code_of(error):
    """Starr's reason; None if something in front of it answered, such as a proxy."""
    try:
        return json.load(error)["code"]
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError):
        return None


def hello(trouble):
    body = {"version": VERSION, "state": "ready"}
    if trouble:
        log(trouble)
        body.update(state="attention", message=trouble)
    known_as = check_version(call("/hello", body))
    if known_as["role"] != "adapter":
        sys.exit("This key belongs to a sorter. Create one for an adapter.")
    paused = " It is paused and gets nothing new." if known_as["paused"] else ""
    log(f"Starr knows this adapter as {known_as['name']}.{paused}")


def check_version(answer):
    if answer["version"] != INTERFACE:
        sys.exit(f"Starr speaks version {answer['version']} of the interface, not {INTERFACE}.")
    return answer


def report(order, status, **more):
    """Tell Starr how far the album is."""
    try:
        answer = call(f"/wanted/{order['id']}/status", {"status": status, **more})
    except Refused as refused:
        if str(refused) == "acquisition.order_not_found":  # Starr was restored from a backup
            raise Withdrawn from None
        raise
    if answer["order"] != "open":
        raise Withdrawn


def handle(order):
    """Work on one album. False if it has to be tried again."""
    done = True
    try:
        result = deliver(order)
    except Withdrawn:
        # The folder stays as it is: another adapter may be writing there already.
        result = "not wanted from here any more"
    except Exception as error:
        result, done = f"failed, {error!r}", False
        # A file name can hold bytes that are no text, which Starr refuses.
        message = str(error).encode(errors="replace").decode()[:200]
        try:
            report(order, "failed", message=message)
        except Withdrawn:
            done = True
    log(f"{order['artist']} - {order['title']}: {result}")
    return done


def deliver(order):
    wrong = brought_in_vain(order)
    report(order, "accepted")
    order["status"] = "accepted"
    # The only place to write to, and only while the album is ours: everything
    # else in the incoming folder belongs to others.
    folder = INCOMING / str(order["id"])
    remove(folder)  # left behind by a restart, or by another adapter
    folder.mkdir()
    report(order, "searching")

    def look(tried):
        return bring(order, folder, tried, lambda p: report(order, "downloading", progress=p))

    found = look(wrong)
    if found is None and wrong and not order["again"]:
        # "Try again" of an admin: the files may be right by now.
        wrong, found = [], look([])
    if found is None:
        remove(folder)
        report(order, "not_found")
        return "not found"
    report(order, "importing")
    remember(order, wrong, found)
    # The mark comes last, and right after it the news.
    (folder / ".done").touch()
    report(order, "delivered")
    return f"delivered {found}"


def brought_in_vain(order):
    """What was delivered for this order before, and wasn't right.

    Also what was right, if the album is wanted a second time: Starr doesn't
    tell these apart, and `deliver` brings it again if there is nothing else.
    """
    known = read_state().get(str(order["id"]), {"wrong": [], "last": None})
    # Without a status the order just came back, so the last delivery wasn't
    # right either. With one it is the same try, going on after a restart.
    if order["status"] is None and known["last"]:
        known = {"wrong": [*known["wrong"], known["last"]], "last": None}
        remember(order, **known)
    return known["wrong"]


def remove(folder):
    """The mark goes first: without it nobody takes the rest for a delivery."""
    if folder.is_dir():
        (folder / ".done").unlink(missing_ok=True)
        shutil.rmtree(folder)


def read_state():
    return json.loads(STATE.read_text()) if STATE.exists() else {}


def remember(order, wrong, last):
    new = STATE.with_name(STATE.name + ".new")
    new.write_text(json.dumps({**read_state(), str(order["id"]): {"wrong": wrong, "last": last}}))
    new.replace(STATE)  # in one step: a power cut leaves the old one


def log(text):
    print(text, flush=True)


def main():
    # A name the terminal can't show must not stop anything.
    sys.stdout.reconfigure(errors="backslashreplace")
    trouble, greeted = None, False
    todo, since, all_read_at = {}, None, 0.0
    while True:
        if not greeted or trouble != problem():
            trouble, greeted = problem(), True
            hello(trouble)
        # The whole list at the start and twice a day, else only what is new.
        if since is None or time.monotonic() - all_read_at > READ_ALL_EVERY:
            todo, since, all_read_at = {}, None, time.monotonic()
        more = True
        while more:
            page = check_version(call("/wanted" if since is None else f"/wanted?since={since}"))
            todo.update((order["id"], order) for order in page["orders"])
            since, more = page["next"], page["more"]
        for number, order in list(todo.items()):
            if trouble or time.monotonic() < order.get("not_before", 0):
                continue
            if handle(order):
                del todo[number]
            else:
                order["not_before"] = time.monotonic() + RETRY_AFTER
        time.sleep(EVERY)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
