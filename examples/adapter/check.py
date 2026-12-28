#!/usr/bin/env python3
"""Plays Starr for your adapter and says what it does right and wrong. EXPERIMENTAL.

It needs Python 3.9 or newer and no packages, and no Starr. It starts your
program itself, more than once:

    python3 check.py -- python3 adapter.py

Your program gets these variables:

    ADAPTER_STARR_URL  where this program plays Starr
    ADAPTER_KEY        the key
    ADAPTER_INCOMING   the incoming folder, in which others have files too
    ADAPTER_MUSIC      albums of placeholder files, as Artist/Album/... (not with --album)
    ADAPTER_STATE      a file it can keep its state in
    ADAPTER_EVERY      1: look at the list every second, so that this doesn't take long

An adapter that doesn't read ADAPTER_MUSIC needs an album it can really find:

    python3 check.py --album "Artist/Album" -- ./my-adapter

The exit code is 0 if nothing is wrong, 1 if something is, and 2 if the check
could not run. What it all means: https://bitoxo.github.io/starr/build-an-adapter/
"""

import argparse
import hashlib
import json
import math
import os
import re
import secrets
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

VERSION = 2
API = "/api/v1/acquisition"
WORKING = ["accepted", "searching", "downloading", "importing", "failed"]
NOTHING = ["not_found", "unavailable"]
OF_ADAPTER = [*WORKING, "delivered", *NOTHING]
OF_SORTER = ["sorting", "sorted", "unclear", "rejected", "returned"]
SORTER_READS = {".flac", ".mp3", ".m4a", ".ogg", ".oga", ".opus"}
DEEPEST = 4  # folders in each other that the sorter reads


# --- Starr, as far as an adapter sees it --------------------------------------
#
# exchanges.json holds calls with the answers of the real server. A test of the
# server and test.py both go through it, so neither can change alone.


class Order:
    def __init__(self, number, artist, title, **facts):
        self.id = number
        self.artist, self.title = artist, title
        self.facts = {
            "releaseGroup": str(uuid.uuid4()),
            "primaryType": "album",
            "secondaryTypes": [],
            "releaseDate": "2001-02-03",
            "releaseDatePrecision": None,
            "tracks": 3,
            **facts,
        }
        self.seq = 0
        self.held = True  # by the adapter
        self.waits = False  # until the adapter is no longer paused
        self.arrived = False
        self.status = None
        self.again = None
        self.reports = []  # (when, status, message, what Starr answered)
        self.delivery = None  # what `Starr.look` found when it was delivered

    def __str__(self):
        name = f"{self.artist} - {self.title}"
        return f'"{name if len(name) <= 60 else name[:60] + "…"}"'

    def last(self):
        return self.reports[-1][1] if self.reports else None

    def seen(self):
        return {
            "id": self.id,
            "artist": self.artist,
            "title": self.title,
            **self.facts,
            "released": True,
            "tracksOnServer": 0,
            "quality": "best",
            "status": self.status,
            "again": self.again,
        }


class Refused(Exception):
    def __init__(self, status, code, **headers):
        super().__init__(code)
        self.status, self.code, self.headers = status, code, headers


class Gone(Exception):
    """No answer: the connection breaks off, or a proxy answers with this status."""


class Starr:
    """The rules of the interface. `answer` is one call."""

    def __init__(self, page=100, now=time.monotonic):
        self.key = secrets.token_urlsafe(32)
        self.page, self.now = page, now
        self.lock = threading.RLock()
        self.orders, self.seq, self.paused = {}, 0, False
        self.windows = {}
        self.calls = []  # (when, method, path, status), refused ones too
        self.mistakes = []  # (status, code, method, path)
        self.greeted = False
        self.go_on = None  # the `next` of the last answer that had `more`
        self.went_on = False
        self.before = None  # called before each answer: (order or None, status or None)
        self.look = lambda order: None  # called when an album is delivered

    def add(self, *orders):
        with self.lock:
            for order in orders:
                self.orders[order.id] = order
                self.offer(order)

    def offer(self, order):
        self.seq += 1
        order.seq, order.held, order.status = self.seq, True, None

    def pause(self):
        """What the adapter has not begun goes to others meanwhile."""
        with self.lock:
            self.paused = True
            for order in self.orders.values():
                order.waits = order.held and order.status is None
                order.held = order.held and not order.waits

    def resume(self):
        with self.lock:
            self.paused = False
            for order in self.orders.values():
                if order.waits:
                    order.waits = False
                    self.offer(order)

    def wrong_album(self, order):
        with self.lock:
            order.again = {"reason": "wrong_album", "message": None}
            self.offer(order)

    def withdraw(self, order):
        with self.lock:
            order.held = False

    def spend(self, what, limit):
        """Use one call of a minute's `limit`."""
        since, used = self.windows.get(what, (self.now(), 0))
        if self.now() - since >= 60:
            since, used = self.now(), 0
        if used >= limit:
            left = max(1, int(60 - (self.now() - since)))
            raise Refused(429, "acquisition.too_many_requests", **{"Retry-After": str(left)})
        self.windows[what] = (since, used + 1)

    def answer(self, method, target, headers, body):
        """Status, body and headers for a call; raises Gone for none at all."""
        url = urlsplit(target)
        try:
            handler, order = self.route(method, url.path)
            scheme, _, key = headers.get("Authorization", "").partition(" ")
            known = scheme.lower() == "bearer" and key.strip() == self.key
            with self.lock:
                self.spend("known" if known else "unknown", 120 if known else 30)
            if not known:
                raise Refused(401, "auth.unauthenticated")
            if len(body) > 16 * 1024:
                raise Refused(413, "acquisition.report_too_large")
            kind = headers.get("Content-Type", "").split(";")[0].strip().lower()
            result = 200, handler(order, url.query, body if kind == "application/json" else b""), {}
        except Refused as refused:
            result = refused.status, {"code": refused.code}, refused.headers
        with self.lock:
            self.calls.append((time.monotonic(), method, target, result[0]))
            if self.key in target:
                self.mistakes.append((0, "key", method, url.path))
            elif result[0] != 200 and not (result[0] == 404 and self.order(order)):
                # Not knowing yet that an order is gone is no mistake.
                self.mistakes.append((result[0], result[1]["code"], method, target))
        return result

    def route(self, method, path):
        for wanted, pattern, handler in (
            ("POST", "/hello", self.hello),
            ("GET", "/wanted", self.wanted),
            ("GET", "/wanted/([^/]+)", self.details),
            ("GET", "/open", self.open),
            ("POST", "/wanted/([^/]+)/status", self.status),
        ):
            match = re.fullmatch(API + pattern, path)
            if match and method == wanted:
                return handler, match[1] if match.groups() else None
        # Every other address of Starr needs a person who is signed in.
        raise Refused(401, "auth.unauthenticated")

    def interfere(self, order=None, status=None):
        if self.before:
            self.before(order, status)

    def hello(self, _, __, body):
        self.interfere()
        hello = fields(body, "version", "state", "message")
        if hello.get("state") not in ("ready", "attention"):
            raise Refused(422, "acquisition.report_invalid")
        one_line(hello.get("version"), 40)
        one_line(hello.get("message"), 200)
        self.greeted = True
        return {"version": VERSION, "name": "Checked", "role": "adapter", "paused": self.paused}

    def wanted(self, _, query, __):
        self.interfere()
        since = parse_qs(query, keep_blank_values=True).get("since", ["0"])
        if len(since) > 1 or not re.fullmatch(r"[0-9]+", since[0]) or int(since[0]) >= 2**63:
            raise Refused(422, "acquisition.since_invalid")
        with self.lock:
            after = int(since[0])
            if after > self.seq:  # from before a backup was restored
                after = 0
            found = [
                order
                for order in sorted(self.orders.values(), key=lambda o: o.seq)
                if order.held
                and order.seq > after
                and order.status != "delivered"
            ]
            page = found[: self.page]
            self.went_on = self.went_on or (self.go_on == since[0])
            self.go_on = str(page[-1].seq) if len(found) > len(page) else self.go_on
            return {
                "version": VERSION,
                "orders": [order.seen() for order in page],
                "next": str(page[-1].seq if page else after),
                "more": len(found) > len(page),
            }

    def order(self, number):
        return self.orders.get(int(number)) if re.fullmatch(r"[0-9]+", number) else None

    def details(self, number, _, __):
        self.interfere()
        order = self.order(number)
        with self.lock:
            if not order or not order.held or order.status == "delivered":
                raise Refused(404, "acquisition.order_not_found")
            known = order.facts["releaseGroup"] is not None
            if known:
                self.spend("details", 5)
            return {
                "version": VERSION,
                "order": order.seen(),
                "artists": [credit(order)] if known else [],
                "editions": [edition(order)] if known else [],
                "editionsComplete": True,
            }

    def open(self, _, __, ___):
        self.interfere()
        raise Refused(403, "auth.forbidden")

    def status(self, number, _, body):
        report = fields(body, "status", "progress", "code", "message")
        status, progress = report.get("status"), report.get("progress")
        if status not in OF_ADAPTER + OF_SORTER:
            raise Refused(422, "acquisition.report_invalid")
        if progress is not None and not 0 <= progress <= 1:
            raise Refused(422, "acquisition.progress_invalid")
        code = report.get("code") or ""
        if status in ("unclear", "rejected", "returned") and (
            not re.fullmatch("[a-z_]{1,40}", code)
            or (status == "returned" and code not in ("wrong_album", "incomplete"))
        ):
            raise Refused(422, "acquisition.code_invalid")
        message = one_line(report.get("message"), 200)
        if status in OF_SORTER:
            raise Refused(422, "acquisition.status_of_other_role")
        order = self.order(number)
        self.interfere(order, status)
        if not order:
            raise Refused(404, "acquisition.order_not_found")
        with self.lock:
            stands = "open" if order.held else "arrived" if order.arrived else "withdrawn"
            if order.held:
                if status == "delivered":
                    order.delivery = self.look(order)
                order.status = status
                order.held = status not in NOTHING
            order.reports.append((time.monotonic(), status, message, stands))
            return {"order": stands}


def fields(body, *known):
    """The fields of a JSON object, all of them known and of the right kind."""

    def no(_):
        raise ValueError

    def fits(name, value):
        if name == "progress":
            return isinstance(value, (int, float)) and not isinstance(value, bool)
        return isinstance(value, str) and not re.search("[\ud800-\udfff]", value)

    try:
        sent = json.loads(body, parse_constant=no)
    except ValueError:
        sent = None
    if not isinstance(sent, dict) or any(
        name not in known or not (value is None or fits(name, value))
        for name, value in sent.items()
    ):
        raise Refused(422, "acquisition.report_invalid")
    return sent


def one_line(text, longest):
    # Without the marks that nobody sees, which Starr takes out as well.
    unseen = "[\u061c\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]"
    text = " ".join(re.sub(unseen, "", re.sub(r"[\x00-\x1f\x7f-\x9f]", " ", text or "")).split())
    if len(text) > longest:
        raise Refused(422, "acquisition.message_too_long")
    return text


def credit(order):
    return {"id": "00000000-0000-4000-b000-000000000001", "name": order.artist, "join": ""}


def edition(order):
    tracks = [
        {
            "id": f"00000000-0000-4000-8000-{n:012}",
            "recording": f"00000000-0000-4000-9000-{n:012}",
            "position": n,
            "title": f"Track {n}",
            "lengthMs": 200_000,
            "artists": [],
        }
        for n in range(1, (order.facts["tracks"] or 1) + 1)
    ]
    return {
        "id": "00000000-0000-4000-a000-000000000001",
        "title": order.title,
        "date": order.facts["releaseDate"],
        "country": "XW",
        "status": "Official",
        "barcode": None,
        "tracks": len(tracks),
        "media": [{"position": 1, "format": "CD", "tracks": tracks}],
    }


def serve(starr, port=0):
    """`starr` on this machine only; stop it with `shutdown`."""

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        disable_nagle_algorithm = True

        def body(self):
            if "chunked" not in self.headers.get("Transfer-Encoding", "").lower():
                return self.rfile.read(int(self.headers.get("Content-Length", 0)))
            whole = b""
            while True:
                size = int(self.rfile.readline().split(b";")[0], 16)
                whole += self.rfile.read(size)
                self.rfile.readline()
                if size == 0:
                    return whole

        def handle_call(self):
            try:
                status, answer, headers = starr.answer(
                    self.command, self.path, self.headers, self.body()
                )
                kind, raw = "application/json", json.dumps(answer).encode()
            except Gone as gone:
                if not gone.args:
                    self.close_connection = True
                    return
                status, kind, headers = gone.args[0], "text/html", {}
                raw = b"<html><h1>Nobody answers here</h1></html>"
            self.send_response(status)
            for name, value in {**headers, "Content-Type": kind}.items():
                self.send_header(name, value)
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_HEAD = handle_call

        def log_message(self, *_):
            pass

    class Server(ThreadingHTTPServer):
        daemon_threads = True

        def handle_error(self, *_):
            pass  # the adapter was stopped in the middle of a call

    server = Server(("127.0.0.1", port), Handler)
    threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True).start()
    return server


# --- The incoming folder ------------------------------------------------------


class Incoming:
    """Watches the folder and knows what was wrong with a delivery."""

    def __init__(self, root):
        self.root = root
        # Of the admin, the sorter and other adapters. Low numbers: no order here has one.
        self.others = {"own", ".starr-returned", "17", "Somebody else"}
        for path in ("own/18", ".starr-returned/pending-19-incomplete", "17", "Somebody else"):
            (root / path).mkdir(parents=True)
            (root / path / "01 - Not yours.flac").write_bytes(b"fLaC not yours")
        (root / "own/18/.done").touch()
        self.before = self.of_others()

    def clear(self, orders):
        """What this program and the adapter left; the folder may be the author's own."""
        for name in {*self.others, *map(str, orders)}:
            shutil.rmtree(self.root / name, ignore_errors=True)

    def of_others(self):
        """What lies there that is none of the adapter's business."""
        found = {}
        for name in self.others:
            found[name] = None if not (self.root / name).is_dir() else ""
            for path, state in listing(self.root / name).items():
                found[f"{name}/{path}"] = (state.st_size, state.st_mtime_ns)
        return found

    def touched(self):
        """What changed in the folders of others since the last time."""
        now, before = self.of_others(), self.before
        self.before = now
        return sorted(p for p in {*now, *before} if now.get(p) != before.get(p))

    def of(self, order):
        return self.root / str(order.id)

    def files(self, order):
        return listing(self.of(order))

    def is_done(self, order):
        return (self.of(order) / ".done").exists()

    def unfinished(self):
        """Files with something in them, wherever the adapter keeps them before `.done`."""
        found = []
        for folder in self.root.iterdir():
            if folder.name in self.others or folder.is_symlink() or (folder / ".done").exists():
                continue
            files = [folder] if folder.is_file() else [folder / f for f in listing(folder)]
            found += [f for f in files if f.is_file() and f.stat().st_size > 1]
        return found

    def judge(self, order):
        """What is wrong with a delivered folder, in sentences."""
        folder, name = self.of(order), f"{order.id}/"
        if folder.is_symlink() or not folder.is_dir():
            there = sorted(f.name for f in self.root.iterdir() if f.name not in self.others)
            there = f" There is {quoted(there)} instead." if there else ""
            return [
                f"It reported `delivered`, but the incoming folder has no folder {name}.{there} "
                "The folder must be named after the `id` of the order."
            ]
        files = self.files(order)
        done = files.pop(".done", None)
        wrong = []
        if done is None:
            wrong.append(
                f"It reported `delivered`, but {name} has no file `.done`. Without it nobody "
                "touches the files. Make it when all files are there, and report after that."
            )
        elif not stat.S_ISREG(done.st_mode):
            wrong.append(f"`.done` in {name} must be a file, not a folder or a link.")
        else:
            later = [f for f, s in files.items() if s.st_ctime_ns > done.st_ctime_ns]
            if later:
                wrong.append(
                    f"{quoted(later)} in {name} changed after `.done` was made. `.done` says that "
                    "everything is there: make it last."
                )
        links = [f for f, s in files.items() if stat.S_ISLNK(s.st_mode)]
        if links:
            wrong.append(f"{quoted(links)} in {name}: a link. Links are not followed; copy files.")
        empty = [f for f, s in files.items() if not s.st_size and Path(f).suffix in SORTER_READS]
        if empty:
            wrong.append(f"{quoted(empty)} in {name}: an empty file.")
        deep = [f for f in files if len(Path(f).parts) > DEEPEST + 1]
        if deep:
            wrong.append(f"{quoted(deep)} in {name}: more than {DEEPEST} folders deep.")
        if not files:
            wrong.append(f"{name} was reported as `delivered`, but holds no files.")
        return wrong

    def is_sortable(self, order):
        return any(Path(f).suffix.lower() in SORTER_READS for f in self.files(order))

    def contents(self, order):
        """The files by what is in them, whatever they are called."""
        paths = [self.of(order) / f for f in self.files(order) if f != ".done"]
        return {digest(path) for path in paths if path.is_file()}

    def take(self, order):
        """What the sorter does: afterwards the folder is gone."""
        shutil.rmtree(self.of(order), ignore_errors=True)


def listing(folder):
    """Every file and link below `folder`, with what changes when it does."""
    found = {}
    for parent, folders, files in os.walk(folder):
        links = [f for f in folders if os.path.islink(os.path.join(parent, f))]
        for name in files + links:
            path = os.path.join(parent, name)
            try:
                found[os.path.relpath(path, folder)] = os.lstat(path)
            except FileNotFoundError:
                pass
    return found


def digest(path):
    with open(path, "rb") as file:
        whole = hashlib.sha256()
        for block in iter(lambda: file.read(1 << 20), b""):
            whole.update(block)
        return whole.hexdigest()


def quoted(names):
    more = f" and {len(names) - 3} more" if len(names) > 3 else ""
    return ", ".join(f'"{n}"' for n in sorted(names)[:3]) + more


# --- The adapter --------------------------------------------------------------


class Program:
    def __init__(self, command, env, verbose):
        self.command, self.env, self.verbose = command, env, verbose
        self.process, self.output = None, deque(maxlen=200)

    def start(self):
        self.process = subprocess.Popen(
            self.command,
            env=self.env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            start_new_session=True,  # so that `stop` reaches what it starts itself
        )
        threading.Thread(target=self.read, args=(self.process.stdout,), daemon=True).start()

    def read(self, stream):
        for line in stream:
            self.output.append(line.rstrip())
            if self.verbose:
                print(f"        | {line.rstrip()}", flush=True)

    def stop(self):
        if self.process is None:
            return
        for hard in (False, True):
            try:
                if os.name == "posix":
                    os.killpg(self.process.pid, signal.SIGKILL if hard else signal.SIGTERM)
                else:
                    self.process.terminate()
            except (ProcessLookupError, PermissionError):
                pass  # it ended by itself
            try:
                self.process.wait(15)
                return
            except subprocess.TimeoutExpired:
                pass


# --- The check ----------------------------------------------------------------


class Stop(Exception):
    """This part can't go on."""


class Check:
    def __init__(self, program, starr, incoming, options, music, outside):
        self.program, self.starr, self.incoming = program, starr, incoming
        self.wait, self.settle, self.albums = options.wait, options.settle, options.album
        self.music = music  # None: the author named albums
        self.canary = outside[0] / "made-by-a-title"
        self.outside = {folder: set(os.listdir(folder)) for folder in outside}
        # Numbers no run before used: an adapter may remember those.
        self.number = int(time.time())
        self.used = 0  # of the albums the author named
        self.taken = []  # orders whose folder the sorter emptied
        self.withdrawn = []
        self.wrongs = 0
        # Before the adapter gets its answer: what comes later is another mistake.
        starr.look = lambda order: (incoming.judge(order), incoming.files(order))
        self.reachable = True

    # What it says.

    def right(self, text):
        print(f"  right   {text}", flush=True)

    def wrong(self, text):
        self.wrongs += 1
        print(f"  WRONG   {text}", flush=True)

    def hint(self, text):
        print(f"  hint    {text}", flush=True)

    def show_output(self):
        if not self.program.verbose:
            for line in list(self.program.output)[-12:]:
                print(f"        | {line}")

    # Orders.

    def order(self, artist, title, **facts):
        self.number += 1
        return Order(self.number, artist, title, **facts)

    def findable(self, title):
        """An album the adapter can bring."""
        if self.music:
            put_album(self.music / "Placeholder Artist" / title)
            return self.order("Placeholder Artist", title)
        artist, title, group = self.albums[self.used % len(self.albums)]
        self.used += 1
        return self.order(artist, title, releaseGroup=group)

    def unknown(self):
        return self.order("Nobody Knows Them", f"No Such Album {secrets.token_hex(4)}")

    # Waiting.

    def until(self, reached, *orders, patience=None):
        """Waits for `reached`; False when no new report came for a while, or it takes ages."""
        patience = patience or self.wait
        began = since = time.monotonic()
        news = None
        while not reached():
            for order in orders:
                failed = [r[2] for r in order.reports if r[1] == "failed"]
                if len(failed) >= 5:
                    self.wrong(
                        f"It reported `failed` {len(failed)} times for {order}, the last time "
                        f'with "{failed[-1]}". Wait some minutes before you try again.'
                    )
                    raise Stop
            if self.program.process.poll() is not None:
                code = self.program.process.returncode
                self.wrong(f"Your program ended by itself (exit code {code}). It should go on.")
                self.show_output()
                self.program.start()
                raise Stop
            latest = [len(o.reports) for o in orders]
            if latest != news:
                since, news = time.monotonic(), latest
            if time.monotonic() - since > patience or time.monotonic() - began > 10 * patience:
                return False
            time.sleep(0.02)
        return True

    def watch(self, seconds):
        self.until(lambda: False, patience=seconds)

    # What every delivery has to be.

    def delivery(self, order, again=False):
        """Waits until the album is delivered, judges the folder and empties it.

        Returns what was in it, or None if nothing was found."""
        if not self.until(lambda: order.last() in ["delivered", *NOTHING], order):
            self.wrong(self.unfinished(order, again))
            self.show_output()
            raise Stop
        if order.last() in NOTHING:
            if not again:
                where = (
                    ", which is in ADAPTER_MUSIC."
                    if self.music
                    else ". Give --album an album that your adapter finds."
                )
                self.wrong(f"It reported `{order.last()}` for {order}{where}")
                raise Stop
            return None
        wrong, before = order.delivery
        self.watch(self.settle)
        after = self.incoming.files(order)
        changed = [
            f
            for f in {*before, *after}
            if f not in before
            or f not in after
            or (after[f].st_size, after[f].st_mtime_ns)
            != (before[f].st_size, before[f].st_mtime_ns)
        ]
        if changed:
            wrong.append(
                f"{quoted(changed)} in {order.id}/ changed after `delivered`. "
                "From then on the folder isn't yours any more."
            )
        contents = self.incoming.contents(order)
        for text in wrong:
            self.wrong(text)
        if not wrong:
            self.right(f"{order.id}/ holds the files of {order}, and `.done` came last.")
            if not self.incoming.is_sortable(order):
                self.hint(
                    "None of the files is FLAC, MP3, M4A, Ogg Vorbis or Opus. Starr's sorter "
                    "will not read others."
                )
        self.incoming.take(order)
        self.taken.append(order)
        return contents

    def unfinished(self, order, again):
        last = order.last()
        if last is None and again:
            return (
                f"The album {order} came back, and nothing happened. It keeps its `id`: don't "
                "skip an order because you had it before."
            )
        if last is None:
            return (
                f"The album {order} was in the list, and nothing was reported about it for "
                f"{self.wait:g} s. If your program looks more rarely, raise --wait."
            )
        message = f" ({order.reports[-1][2]})" if order.reports[-1][2] else ""
        done = (
            " `.done` is there, but Starr only learns it from `delivered`."
            if self.incoming.is_done(order)
            else ""
        )
        return f"{order} was never finished. The last report was `{last}`{message}.{done}"

    # The parts, in this order. The docstring is what is printed.

    def start(self):
        """The adapter starts, and is paused"""
        self.starr.pause()
        self.program.start()
        calls = self.starr.calls
        if not self.until(lambda: calls):
            url = self.program.env["ADAPTER_STARR_URL"]
            self.wrong(
                f"Your program never called {url}{API}/..., the address in ADAPTER_STARR_URL."
            )
            self.show_output()
        # If all are refused, the reason is among the mistakes.
        if not calls or not self.until(lambda: any(c[3] == 200 for c in calls)):
            self.reachable = False
            raise Stop
        self.watch(self.settle)
        self.right("It called Starr with its key, and goes on while it is paused.")
        if not self.starr.greeted:
            self.hint(
                "It didn't say hello. The admin then sees neither its version nor what it needs."
            )

    def new(self):
        """A new album"""
        order = self.findable("First Album")
        self.starr.add(order)
        if self.delivery(order):
            self.right("It reported `delivered`.")

    def nothing(self):
        """An album nobody has"""
        order = self.unknown()
        self.starr.add(order)
        if not self.until(lambda: order.last() in ["delivered", *NOTHING], order):
            last = f"The last report was `{order.last()}`." if order.last() else "It said nothing."
            self.wrong(
                f"It never reported `not_found` for {order}, which doesn't exist. {last} "
                "Without it the next service has to wait a day for the album."
            )
        elif order.last() == "delivered":
            self.wrong(f"It delivered something for {order}, which doesn't exist.")
            self.incoming.take(order)
            self.taken.append(order)
        else:
            self.right(f"It reported `{order.last()}`.")

    def withdrawn_while_loading(self):
        """Withdrawn while loading"""
        order = self.findable("Withdrawn Album")

        def before(called, status):
            if called is order and status in ("downloading", "importing", "delivered"):
                self.starr.withdraw(order)

        self.starr.before = before
        self.starr.add(order)
        if not self.until(lambda: not order.held, order):
            self.wrong(self.unfinished(order, False))
            raise Stop
        if order.last() in NOTHING:
            self.wrong(f"It reported `{order.last()}` for {order}, which it should find.")
            raise Stop
        self.watch(max(self.settle, 1))
        self.withdrawn.append(order)
        went_on = sum(r[3] == "withdrawn" for r in order.reports) > 3
        if went_on:
            self.wrong("It went on reporting after Starr had answered `withdrawn`. Stop then.")
        if self.finished_all_the_same(order):
            self.wrong(
                f"Starr answered `withdrawn`, and your program finished {order.id}/ with `.done` "
                "all the same. The folder may be another service's by then: leave it alone."
            )
            self.withdrawn.remove(order)
        elif order.reports[0][3] != "open" or self.first_withdrawn(order) == "delivered":
            self.hint(
                "It reported neither `downloading` nor `importing`, so Starr could only answer "
                "`withdrawn` when all was done. Report while you load, and stop at that answer."
            )
        elif not went_on:
            self.right("It stopped when Starr answered `withdrawn`.")

    def finished_all_the_same(self, order):
        """`.done` was made after the first answer that the album is withdrawn."""
        return self.first_withdrawn(order) != "delivered" and self.incoming.is_done(order)

    def first_withdrawn(self, order):
        return next(r[1] for r in order.reports if r[3] == "withdrawn")

    def wrong_album(self):
        """The wrong album comes back"""
        order = self.findable("Wrong Album")
        if self.music:
            put_album(self.music / "Placeholder Artist" / "Wrong Album!")
        self.starr.add(order)
        first = self.delivery(order)
        order.reports.clear()
        self.starr.wrong_album(order)
        second = self.delivery(order, again=True)
        if second is None:
            self.right(f"It looked again and reported `{order.last()}`.")
        elif second == first:
            self.wrong(
                "Starr said that these files were the wrong album (`again`), and it delivered "
                "the same files once more. Remember what you delivered for an order."
            )
        else:
            self.right("It brought something else.")

    def pages(self):
        """More albums than fit in one answer"""
        orders = [self.unknown() for _ in range(5)]
        self.starr.page = 3
        self.starr.add(*orders)
        self.starr.go_on, self.starr.went_on = None, False
        done = self.until(lambda: all(o.reports for o in orders), *orders)
        missed = [o for o in orders if not o.reports]
        if done and not self.starr.went_on:
            self.wrong(
                "The list had `more: true`, and it never asked again with that `next` as "
                "`since`. It saw the other albums only because the first were done: with 100 "
                "albums in work the rest would stay hidden."
            )
        elif done:
            self.right("It found the albums of the second answer too.")
        else:
            self.wrong(
                f"The list had `more: true`, and {len(missed)} of 5 albums were never reported "
                "on. Ask again with the `next` you got, until `more` is false."
            )

    def slowed_down(self):
        """Starr asks for fewer calls (429)"""
        order, pause = self.findable("Slow Album"), 4
        refusals, refused, early = [], set(), []

        def before(called, status):
            now = time.monotonic()
            what = (called, status)
            if refusals and now < refusals[-1] + pause:
                # Another call may not know of the refusal yet; the same one does.
                if what in refused:
                    early.append(now - refusals[-1])
                refused.add(what)
                left = refusals[-1] + pause - now
            elif called is order and len(refusals) < (2 if status == "delivered" else 1):
                refusals.append(now)
                refused.clear()
                refused.add(what)
                left = pause
            else:
                return
            seconds = str(math.ceil(left))
            raise Refused(429, "acquisition.too_many_requests", **{"Retry-After": seconds})

        self.starr.before = before
        self.starr.add(order)
        try:
            self.delivery(order)
        finally:
            if early:
                self.wrong(
                    f"Starr answered 429 with `Retry-After: {pause}`, and your program made the "
                    f"same call again after {early[0]:.1f} s. Wait the seconds."
                )
        if not early:
            self.right("It waited, and no report was lost.")

    def away(self):
        """Starr is away for a while"""
        order, pause = self.findable("Patient Album"), 8
        began = []

        def before(called, status):
            if called is order and status == "delivered" and not began:
                began.append(time.monotonic())
            if began and time.monotonic() < began[0] + pause:
                began.append(None)
                # In turns: the connection breaks, or a proxy says so, not always with 502.
                raise Gone(*[[], [502], [404]][len(began) % 3])

        self.starr.before = before
        self.starr.add(order)
        self.delivery(order)
        self.right("It reported `delivered` again when Starr was back.")

    def restart(self):
        """A restart in the middle"""
        order = self.findable("Interrupted Album")
        reached, killed = threading.Event(), threading.Event()

        def before(called, status):
            started = status in WORKING and self.incoming.unfinished()
            if called is order and (started or status == "delivered"):
                reached.set()
                killed.wait(40)
                raise Gone

        self.starr.before = before
        self.starr.add(order)
        if not self.until(reached.is_set, order):
            self.wrong(self.unfinished(order, False))
            raise Stop
        self.program.stop()
        half = self.leave_half_a_file()
        self.starr.before = None
        killed.set()
        calls = len(self.starr.calls)
        self.program.start()
        contents = self.delivery(order)
        if half in contents:
            self.wrong(
                "A restart can leave half a file, and it delivered that file as it was. Empty "
                "the folder before you begin."
            )
        else:
            self.right("After the restart it finished the album.")
        lists = [c[2] for c in self.starr.calls[calls:] if c[2].startswith(f"{API}/wanted")]
        if "since=" in lists[0]:
            self.hint(
                "After the start it asked with `since`. Ask for the whole list then: only that "
                "one shows which albums are gone or changed."
            )

    def leave_half_a_file(self):
        """Cuts the newest file as a power cut would; what it is then."""
        # Never the author's own file, to which a link leads.
        files = [f for f in self.incoming.unfinished() if f.lstat().st_nlink == 1]
        files = [f for f in files if not f.is_symlink()]
        if not files:
            return None
        newest = max(files, key=lambda f: f.stat().st_mtime_ns)
        half = newest.read_bytes()[: newest.stat().st_size // 2]
        newest.unlink()
        newest.write_bytes(half)
        return digest(newest)

    def awkward(self):
        """Names with awkward characters"""
        orders = [
            self.order('Ünï "Quoted" & Söhne', "What / Why: <1> * | ?"),
            self.order("..", "../../../outside", releaseGroup=None),
            self.order("/", "/", releaseGroup=None, tracks=None),
            self.order("-rf", "Très long … " * 30),
            # Run by a shell, it leaves a file where `tidy` looks.
            self.order(f"$(touch {self.canary})", f"`touch {self.canary}`; 🎵."),
        ]
        if self.music:
            put_album(self.music / "Ünï _Quoted_ & Söhne" / "What _ Why_ _1_ _ _ _")
        self.starr.add(*orders)
        final = ["delivered", *NOTHING]
        done = self.until(lambda: all(o.last() in final for o in orders), *orders)
        self.watch(self.settle)
        for order in orders:
            if order.last() == "delivered":
                for text in order.delivery[0]:
                    self.wrong(text)
                self.incoming.take(order)
                self.taken.append(order)
            elif order.last() not in NOTHING:
                self.wrong(self.unfinished(order, False))
        if done:
            found = sum(o.last() == "delivered" for o in orders)
            self.right(f"All {len(orders)} of them were dealt with, {found} delivered.")

    def tidy(self):
        """The folders at the end"""
        wrongs = self.wrongs
        back = [str(o.id) for o in self.taken if self.incoming.of(o).exists()]
        if back:
            self.wrong(f"{quoted(back)}: written to after `delivered`, when it was emptied.")
        late = [str(o.id) for o in self.withdrawn if self.finished_all_the_same(o)]
        if late:
            self.wrong(f"{quoted(late)} got its `.done` after Starr had answered `withdrawn`.")
        for folder, known in self.outside.items():
            new = set(os.listdir(folder)) - known
            if new:
                self.wrong(f"{quoted(new)} was written outside of the incoming folder.")
        orders = {str(o.id) for o in self.starr.orders.values()}
        left = {f.name for f in self.incoming.root.iterdir()} - orders - self.incoming.others
        if left:
            self.wrong(
                f"{quoted(left)} in the incoming folder is not the `id` of an order. Write only "
                "to the folders of your orders."
            )
        if self.wrongs == wrongs:
            self.right("Nothing is where it doesn't belong, as far as this program can see.")

    PARTS = {
        "new": new,
        "nothing": nothing,
        "withdrawn": withdrawn_while_loading,
        "wrong-album": wrong_album,
        "pages": pages,
        "429": slowed_down,
        "away": away,
        "restart": restart,
        "names": awkward,
    }

    def run(self, only):
        chosen = [part for name, part in self.PARTS.items() if not only or name in only]
        parts, bad = [Check.start, *chosen, Check.tidy], 0
        for number, part in enumerate(parts, 1):
            print(f"{number}. {part.__doc__}", flush=True)
            wrongs = self.wrongs
            try:
                part(self)
            except Stop:
                pass
            for order in self.starr.orders.values():
                self.starr.withdraw(order)
            self.starr.before, self.starr.page = None, 100
            self.starr.resume()
            self.explain_mistakes()
            touched = self.incoming.touched()
            if touched:
                self.wrong(
                    f"{quoted(touched)} in the incoming folder belongs to others, and your "
                    "program changed it. Touch only the folders of orders you have."
                )
            bad += self.wrongs > wrongs
            if not self.reachable:
                print("\nThe check ends here: the rest needs a program that reaches Starr.")
                return 1
        if bad:
            print(f"\n{bad} of {len(parts)} parts went wrong.")
            return 1
        print("\nAll right. Starr can work with this adapter.")
        return 0

    def explain_mistakes(self):
        """Calls Starr refused, each kind once."""
        with self.starr.lock:
            mistakes, self.starr.mistakes = self.starr.mistakes, []
            full = any(used >= 120 for what, (_, used) in self.starr.windows.items())
        kinds = {(status, code): call for status, code, *call in reversed(mistakes)}
        for (status, code), (method, path) in kinds.items():
            if status != 429:
                why = MISTAKES.get(code, f"Starr refused it with {status}, {code}.")
                self.wrong(f"{method} {path[:120]}: {why}")
        if full:
            self.hint(
                "It made 120 calls in a minute, and Starr takes no more. Look at the list once a "
                "minute, and report progress every few seconds."
            )
            self.starr.windows.clear()


MISTAKES = {
    "key": "the key is in the address, and addresses end up in logs. Send it as a header, "
    "`Authorization: Bearer <key>`.",
    "auth.unauthenticated": "Starr answered 401. Either the header `Authorization: Bearer <key>` "
    "with the key in ADAPTER_KEY is missing, or Starr has no such call for a service.",
    "auth.forbidden": "this call is for the sorter only.",
    "acquisition.order_not_found": "you never had an order with this ID.",
    "acquisition.report_too_large": "the body is larger than 16 KB.",
    "acquisition.since_invalid": "`since` has to be the `next` of an answer, unchanged.",
    "acquisition.report_invalid": "Starr can't read this. Send JSON with `Content-Type: "
    "application/json`, a `status` (or `state`) from the documentation and no other fields.",
    "acquisition.status_of_other_role": "only the sorter reports this status.",
    "acquisition.progress_invalid": "`progress` goes from 0 to 1, not to 100.",
    "acquisition.message_too_long": "`message` has at most 200 characters, `version` 40.",
    "acquisition.code_invalid": "only the sorter reports a `code`.",
}


def put_album(folder):
    """An album of placeholder files: no music, and no two alike."""
    folder.mkdir(parents=True)
    for number, name in enumerate(["First", "Second", "Third"], 1):
        (folder / f"{number:02} - {name}.flac").write_bytes(b"fLaC" + os.urandom(100_000))


def album(text):
    """Artist/Album, with the release group ID behind it if you like."""
    artist, _, title = text.partition("/")
    group = re.search("/([0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12})$", title)
    if group:
        title, group = title[: group.start()], group[1]
    if not artist or not title:
        raise argparse.ArgumentTypeError('write it as "Artist/Album"')
    return artist, title, group


def could_not(text):
    print(text, file=sys.stderr)
    return 2


def main():
    about, _, more = __doc__.partition("\n\n")
    parser = argparse.ArgumentParser(
        description=about,
        epilog=more,
        formatter_class=argparse.RawDescriptionHelpFormatter,
        usage="check.py [options] -- command that starts your adapter",
    )
    option = parser.add_argument
    option("command", nargs="+", help=argparse.SUPPRESS)
    option(
        "--album",
        action="append",
        type=album,
        help='an album your adapter finds, as "Artist/Album" or "Artist/Album/<release group ID>"; '
        "can be given several times",
    )
    option(
        "--wait",
        type=float,
        default=150,
        help="seconds without a report after which one counts as missing (default: 150)",
    )
    option("--settle", type=float, default=3, help="seconds to watch a folder (default: 3)")
    option("--only", action="append", choices=Check.PARTS, help="only this part; can be repeated")
    option("--port", type=int, default=0, help="a fixed port, for a container")
    option("--incoming", type=Path, help="a fixed incoming folder, for a container; empty")
    option("--verbose", action="store_true", help="show what your program prints")
    options = parser.parse_args()

    if options.incoming and (not options.incoming.is_dir() or any(options.incoming.iterdir())):
        return could_not(f"{options.incoming} has to be an empty folder.")
    if not shutil.which(options.command[0]):
        return could_not(f"There is no program {options.command[0]}.")
    starr = Starr()
    try:
        server = serve(starr, options.port)
    except OSError as error:
        return could_not(f"Port {options.port} can't be used: {error}")
    temp = Path(tempfile.mkdtemp(prefix="starr-check-")).resolve()
    # Two folders around it, to notice what is written past the incoming folder.
    inner = temp / "around" / "around"
    root = options.incoming.resolve() if options.incoming else inner / "incoming"
    music, state = temp / "music", temp / "state"
    for folder in (inner, root, music, state):
        folder.mkdir(parents=True, exist_ok=True)
    env = {
        **os.environ,
        "ADAPTER_STARR_URL": f"http://127.0.0.1:{server.server_port}",
        "ADAPTER_KEY": starr.key,
        "ADAPTER_INCOMING": str(root),
        "ADAPTER_STATE": str(state / "state.json"),
        "ADAPTER_EVERY": "1",
        "PYTHONUNBUFFERED": "1",
    }
    env.pop("ADAPTER_KEY_FILE", None)
    if not options.album:
        env["ADAPTER_MUSIC"] = str(music)
    # A CI job that is cancelled must not leave the adapter behind.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(2))
    program = Program(options.command, env, options.verbose)
    incoming = Incoming(root)
    outside = [temp, temp / "around", inner]
    try:
        check = Check(program, starr, incoming, options, None if options.album else music, outside)
        return check.run(options.only)
    except KeyboardInterrupt:
        return could_not("\nStopped.")
    finally:
        program.stop()
        server.shutdown()
        incoming.clear(starr.orders)
        shutil.rmtree(temp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
