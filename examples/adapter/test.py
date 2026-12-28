#!/usr/bin/env python3
"""Tests of the sample and of the check program: `python3 examples/adapter/test.py`.

The sample passes the check, and the sample with one mistake put into it fails
with the sentence that explains the mistake.
"""

import json
import os
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
import check  # noqa: E402

HERE = Path(__file__).resolve().parent
SAMPLE = (HERE / "adapter.py").read_text(encoding="utf-8")

TOUCH = '        (folder / ".done").touch()\n'
# Part of the check, what is replaced in the sample, by what, and the sentence.
MISTAKES = [
    ("new", TOUCH, "", "has no file `.done`"),
    (
        "new",
        TOUCH,
        TOUCH + '        time.sleep(0.05)\n        (folder / "cover.jpg").write_text("late")\n',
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
        '        log(f"{name}: delivered {found}")',
        '        (folder / "late.txt").write_text("late")',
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
    ("nothing", '            report(order, "not_found")\n', "", "never reported `not_found`"),
    ("withdrawn", "        raise Withdrawn\n", "        pass\n", "finished"),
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
    (
        "away",
        "            why = error  # no connection",
        '            return {"order": "open"}  # no connection',
        "Starr only learns it from `delivered`",
    ),
    ("away", "            why = error  # no connection", "            raise SystemExit(3)  #",
     "ended by itself (exit code 3)"),
    (
        "restart",
        "        remove(folder)  # left behind by a restart, or by another adapter\n"
        "        folder.mkdir()\n",
        "        folder.mkdir(exist_ok=True)\n",
        None,  # it overwrites the half file, which is as good
    ),
    (
        "restart",
        "        remove(folder)  # left behind by a restart, or by another adapter\n"
        "        folder.mkdir()\n",
        "        folder.mkdir(exist_ok=True)\n"
        "        global shutil\n"
        "        import types, shutil as real\n"
        "        shutil = types.SimpleNamespace(rmtree=real.rmtree, copyfile=lambda a, b: "
        "b.exists() or real.copyfile(a, b))\n",
        "delivered the half file",
    ),
    (
        "names",
        '    folder = INCOMING / str(order["id"])\n',
        '    folder = INCOMING / str(order["id"])\n'
        '    (INCOMING / ("Album " + order["title"].replace("/", "_"))[:20]).mkdir(exist_ok=True)\n',
        "is not the `id` of an order",
    ),
    (
        "names",
        '    folder = INCOMING / str(order["id"])\n',
        '    folder = INCOMING / str(order["id"])\n'
        '    if ".." in order["title"]:\n        (INCOMING / "../outside").mkdir(exist_ok=True)\n',
        "written outside of the incoming folder",
    ),
]


def run(adapter, *options):
    command = [sys.executable, str(HERE / "check.py"), *options, "--", sys.executable, adapter]
    done = subprocess.run(
        command, capture_output=True, text=True, encoding="utf-8",
        env={**os.environ, "PYTHONIOENCODING": "utf-8"},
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
            with self.subTest(part=part, instead_of=old.strip()):
                self.assertEqual(code, 1 if sentence else 0, said)
                wrong = [line for line in said.splitlines() if "WRONG" in line]
                if sentence:
                    self.assertTrue(any(sentence in line for line in wrong), said)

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
            headers = {
                "Authorization": f"Bearer {step.get('key', starr.key)}",
                "Content-Type": "application/json",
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
