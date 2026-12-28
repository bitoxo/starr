#!/usr/bin/env python3
"""Tests of the sample and of the check program: `python3 examples/adapter/test.py`.

The sample passes the check, and the sample with one mistake put into it fails
with the sentence that explains the mistake.
"""

import ast
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
import check  # noqa: E402

HERE = Path(__file__).resolve().parent
SAMPLE = (HERE / "adapter.py").read_text(encoding="utf-8")

TOUCH = '    (folder / ".done").touch()\n'
EMPTY = (
    "    remove(folder)  # left behind by a restart, or by another adapter\n    folder.mkdir()\n"
)
# Part of the check, what is replaced in the sample, by what, and the sentence.
MISTAKES = [
    ("new", TOUCH, "", "has no file `.done`"),
    (
        "new",
        TOUCH,
        TOUCH + '    time.sleep(0.05)\n    (folder / "cover.jpg").write_text("late")\n',
        "changed after `.done` was made",
    ),
    (
        "new",
        'INCOMING / str(order["id"])',
        'INCOMING / order["title"]',
        "must be named after the `id` of the order",
    ),
    (
        "new",
        '    return f"delivered {found}"',
        '    (folder / "late.txt").write_text("late")\n    return ""',
        "changed after `delivered`",
    ),
    ("new", "progress=p)", "progress=p * 100)", "`progress` goes from 0 to 1, not to 100"),
    ("new", '{"status": status, **more}', '{"state": status}', "Starr can't read this"),
    ("new", "shutil.copyfile(file, target)", "target.symlink_to(file)", "Links are not followed"),
    (
        "new",
        "    todo, since, all_read_at = {}, None, 0.0\n",
        "    todo, since, all_read_at = {}, None, 0.0\n"
        "    for other in INCOMING.iterdir():\n        remove(other)\n",
        "belongs to others",
    ),
    ("new", "Bearer {KEY}", "Bearer wrong", "Starr answered 401"),
    ("new", 'API + path', 'API + path + "?key=" + KEY', "addresses end up in logs"),
    ("nothing", '        report(order, "not_found")\n', "", "never reported `not_found`"),
    ("withdrawn", "        raise Withdrawn\n", "        pass\n", "all the same"),
    ("wrong-album", "name in tried or", "", "the same files once more"),
    (
        "wrong-album",
        "        for number, order in list(todo.items()):\n",
        "        for number, order in list(todo.items()):\n"
        '            if order["again"]:\n                continue\n',
        "came back, and nothing happened",
    ),
    (
        "pages",
        'for order in page["orders"])',
        'for order in page["orders"] if len(page["orders"]) != 2)',
        "2 of 5 albums were never reported on",
    ),
    ("429", "wait = int(seconds) if seconds.isdigit() else 60", "wait = 0.2", "Wait the seconds"),
    ("429", "wait = int(seconds) if seconds.isdigit() else 60", "wait = 2", "Wait the seconds"),
    ("new", "    found = look(", "    raise OSError(1, 'x')\n    found = look(", "`failed` ("),
    (
        "new",
        "    new.write_text(",
        "    raise OSError(28, 'No space left')\n    new.write_text(",
        "`failed` ([Errno 28] No space left)",
    ),
    ("new", "RETRY_AFTER = 15 * 60", "RETRY_AFTER = 0\nshutil.copyfile = None", "`failed` 5 times"),
    (
        "pages",
        'since, more = page["next"], page["more"]',
        "since, more = None, False",
        "never asked again with that `next`",
    ),
    (
        "away",
        "            why = error  # no connection",
        '            return {"order": "open"}  # no connection',
        "Starr only learns it from `delivered`",
    ),
    ("away", "            why = error  # no connection", "            sys.exit(3)  #",
     "ended by itself (exit code 3)"),
    (
        "restart",
        EMPTY,
        "    folder.mkdir(exist_ok=True)\n",
        None,  # it overwrites the half file, which is as good
    ),
    (
        "restart",
        EMPTY,
        "    folder.mkdir(exist_ok=True)\n"
        "    global shutil\n"
        "    import types, shutil as real\n"
        "    shutil = types.SimpleNamespace(rmtree=real.rmtree, copyfile=lambda a, b: "
        "b.exists() or real.copyfile(a, b))\n",
        "delivered that file as it was",
    ),
    (
        "names",
        '    folder = INCOMING / str(order["id"])\n',
        '    folder = INCOMING / str(order["id"])\n'
        '    (INCOMING / ("Album " + str(len(order["title"])))).mkdir(exist_ok=True)\n',
        "is not the `id` of an order",
    ),
    (
        "names",
        '    folder = INCOMING / str(order["id"])\n',
        '    folder = INCOMING / str(order["id"])\n'
        '    if ".." in order["title"]:\n        (INCOMING / "../outside").mkdir(exist_ok=True)\n',
        "written outside of the incoming folder",
    ),
    (
        "names",
        '    folder = INCOMING / str(order["id"])\n',
        '    folder = INCOMING / str(order["id"])\n'
        "    os.system('echo \"' + order['title'] + '\"')\n",
        "written outside of the incoming folder",
    ),
]


def run(adapter, *options, env=None):
    command = [sys.executable, str(HERE / "check.py"), *options, "--", sys.executable, adapter]
    done = subprocess.run(
        command, capture_output=True, text=True, encoding="utf-8",
        env={**os.environ, "PYTHONIOENCODING": "utf-8", **(env or {})},
    )
    return done.returncode, done.stdout + done.stderr


class Kit(unittest.TestCase):
    maxDiff = None

    def test_the_sample_passes(self):
        code, said = run(str(HERE / "adapter.py"), "--settle", "0.5", "--wait", "60")
        self.assertEqual(code, 0, said)
        self.assertNotIn("WRONG", said)
        self.assertNotIn("hint", said)
        self.assertIn("All 5 of them were dealt with, 1 delivered.", said)

    def test_every_mistake_is_explained(self):
        def one(number, mistake):
            part, old, new, _ = mistake
            self.assertEqual(SAMPLE.count(old), 1, old)
            adapter = Path(temp) / f"mistake{number}.py"
            adapter.write_text(SAMPLE.replace(old, new), encoding="utf-8")
            return run(str(adapter), "--only", part, "--settle", "0.5", "--wait", "9")

        with tempfile.TemporaryDirectory() as temp, ThreadPoolExecutor(8) as pool:
            results = list(pool.map(one, range(len(MISTAKES)), MISTAKES))
        for (part, old, _, sentence), (code, said) in zip(MISTAKES, results):
            with self.subTest(part=part, instead_of=old.strip(), sentence=sentence):
                self.assertEqual(code, 1 if sentence else 0, said)
                wrong = [line for line in said.splitlines() if "WRONG" in line]
                if sentence:
                    self.assertTrue(any(sentence in line for line in wrong), said)

    def test_it_needs_nothing_newer_than_python_3_9(self):
        for name in ("adapter.py", "check.py"):
            ast.parse((HERE / name).read_text(encoding="utf-8"), feature_version=(3, 9))

    def test_the_files_of_the_author_stay_whole(self):
        """Also where an adapter delivers links to them."""
        for link in ("target.symlink_to(file)", "os.link(file, target)"):
            with self.subTest(link), tempfile.TemporaryDirectory() as temp:
                album = Path(temp).resolve() / "music" / "A" / "B"
                check.put_album(album)
                before = [f.read_bytes() for f in sorted(album.iterdir())]
                adapter = Path(temp) / "adapter.py"
                adapter.write_text(
                    SAMPLE.replace("shutil.copyfile(file, target)", link), encoding="utf-8"
                )
                env = {"ADAPTER_MUSIC": str(album.parent.parent)}
                options = ("--album", "A/B", "--only", "restart", "--settle", "0.5")
                code, said = run(str(adapter), *options, env=env)
                self.assertEqual(code, "symlink" in link, said)
                self.assertEqual([f.read_bytes() for f in sorted(album.iterdir())], before)

    def three_alike(self, temp):
        """Three albums that could be the one ordered, and a Starr to order it."""
        (temp / "incoming").mkdir()
        for title in ("Title", "Title!", "Title?"):
            check.put_album(temp / "music" / "Artist" / title)
        starr = check.Starr()
        server = check.serve(starr)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return starr, {
            **os.environ,
            "ADAPTER_STARR_URL": f"http://127.0.0.1:{server.server_port}",
            "ADAPTER_KEY": starr.key,
            "ADAPTER_INCOMING": str(temp / "incoming"),
            "ADAPTER_MUSIC": str(temp / "music"),
            "ADAPTER_STATE": str(temp / "state.json"),
            "ADAPTER_EVERY": "0.1",
        }

    def test_after_try_again_it_first_brings_what_was_not_wrong_yet(self):
        with tempfile.TemporaryDirectory() as temp:
            starr, env = self.three_alike(Path(temp))
            order, brought, asked = check.Order(5, "Artist", "Title"), [], threading.Semaphore(0)

            def before(_, status):
                if status == "delivered":
                    brought.append(which(Path(temp)))
                    asked.release()

            starr.before = before
            starr.add(order)
            program = subprocess.Popen(
                [sys.executable, str(HERE / "adapter.py")], env=env, stdout=subprocess.DEVNULL
            )
            try:
                # The admin's "Try again" starts anew: nothing is said to be wrong.
                for again in (True, False, False):
                    self.assertTrue(asked.acquire(timeout=20))
                    time.sleep(0.3)
                    if again:
                        starr.wrong_album(order)
                    else:
                        order.again = None
                        starr.add(order)
                self.assertTrue(asked.acquire(timeout=20))
            finally:
                program.kill()
                program.wait()
            # At last once more what there is: somebody may have put it right.
            self.assertEqual(brought, ["Title", "Title!", "Title?", "Title"])

    def test_a_restart_does_not_forget_what_was_wrong(self):
        """The sample is stopped while it reports the second try for an album."""
        with tempfile.TemporaryDirectory() as temp:
            starr, env = self.three_alike(Path(temp))
            order = check.Order(5, "Artist", "Title")
            starr.add(order)
            brought = []
            for stop in (False, True, False):
                asked = threading.Event()

                def before(_, status, stop=stop, asked=asked):
                    if status == "delivered":
                        brought.append(which(Path(temp)))
                        asked.set()
                        if stop:
                            raise check.Refused(503, "away")

                starr.before = before
                program = subprocess.Popen(
                    [sys.executable, str(HERE / "adapter.py")], env=env, stdout=subprocess.DEVNULL
                )
                self.assertTrue(asked.wait(20))
                time.sleep(0.3)
                program.kill()
                program.wait()
                if len(brought) == 1:
                    starr.wrong_album(order)
            self.assertEqual(brought, ["Title", "Title!", "Title!"])

    def test_a_program_that_cannot_start_is_no_fault_of_the_adapter(self):
        command = [sys.executable, str(HERE / "check.py"), "--", "no-such-program"]
        done = subprocess.run(command, capture_output=True, text=True)
        self.assertEqual(done.returncode, 2, done.stdout)

    def test_the_check_answers_like_the_server(self):
        kit = json.loads((HERE / "exchanges.json").read_text(encoding="utf-8"))
        clock = [1000.0]
        starr = check.Starr(now=lambda: clock[0])
        server = check.serve(starr)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        base = f"http://127.0.0.1:{server.server_port}{check.API}"
        orders, known = {}, {}

        def admin(does):
            what, _, name = does.rpartition(" ")
            if what == "want":
                facts = dict(kit["albums"][name])
                artist, title = facts.pop("artist"), facts.pop("title")
                orders[name] = check.Order(100 + len(orders), artist, title, **facts)
                starr.add(orders[name])
            elif what == "wrong album":
                starr.wrong_album(orders[name])
            elif what == "arrived":
                starr.withdraw(orders[name])
                orders[name].arrived = True
            elif does in ("pause", "resume"):
                getattr(starr, does)()
            else:
                self.assertEqual(does, "minute")
                clock[0] += 60

        for step in kit["steps"]:
            if "admin" in step:
                admin(step["admin"])
                continue
            method, path = step["call"].split(" ")
            for name, value in known.items():
                path = path.replace(name, str(value))
            body = json.dumps(step["body"]).encode() if "body" in step else None
            if "raw" in step:
                body = step["raw"].replace("<17000 bytes>", "x" * 17_000).encode()
            headers = {
                "Authorization": f"Bearer {step.get('key', starr.key)}",
                "Content-Type": step.get("type", "application/json"),
            }
            for _ in range(step.get("times", 1)):
                request = urllib.request.Request(base + path, body, headers, method=method)
                try:
                    with urllib.request.urlopen(request) as answer:
                        status, got = answer.status, json.load(answer)
                except urllib.error.HTTPError as error:
                    with error:
                        status, got = error.code, json.load(error)
                    if status == 429:
                        self.assertIn(int(error.headers["Retry-After"]), range(1, 61))
                with self.subTest(step=step["call"], body=step.get("body")):
                    self.assertEqual(status, step["status"], got)
                    if "answer" in step:
                        self.assertEqual(got, fill(step["answer"], got, known))


def which(temp):
    """Whose files lie in the incoming folder."""
    brought = list((temp / "incoming" / "5").glob("*.flac"))
    albums = (temp / "music" / "Artist").iterdir()
    return next(
        a.name
        for a in albums
        if all((a / f.name).read_bytes() == f.read_bytes() for f in brought)
    )


def fill(expected, got, known):
    """`expected` with its `<names>`; one that is new takes its value from `got`."""
    if isinstance(expected, dict):
        got = got if isinstance(got, dict) else {}
        return {k: fill(v, got.get(k), known) for k, v in expected.items()}
    if isinstance(expected, list):
        got = got if isinstance(got, list) else []
        return [fill(v, got[i] if i < len(got) else None, known) for i, v in enumerate(expected)]
    if isinstance(expected, str) and expected.startswith("<"):
        kind = str if expected.startswith("<next") else int
        if expected not in known and type(got) is kind:
            known[expected] = got
        return known.get(expected)
    return expected


if __name__ == "__main__":
    unittest.main()
