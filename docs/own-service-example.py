#!/usr/bin/env python3
"""Reads the albums Starr gives this service and reports a state for each. EXPERIMENTAL.

An example for https://bitoxo.github.io/starr/own-service/: it gets no music. Python only, no packages.

    STARR_URL=https://starr.example.org STARR_KEY=... python3 own-service-example.py

Set STARR_STATUS to report another state than "accepted", and ONCE=1 to stop
after one round.
"""

import json
import os
import time
import urllib.error
import urllib.request

API = os.environ["STARR_URL"].rstrip("/") + "/api/v1/acquisition"
WANTED = f"{API}/wanted"
KEY = os.environ["STARR_KEY"]
STATUS = os.environ.get("STARR_STATUS", "accepted")
VERSION = 2
EVERY = 60  # seconds
FULL_EVERY = 12 * 60 * 60  # twice a day: without news for one, an album goes to the next service


def call(url, body=None):
    """The answer of Starr; waits when it asks for fewer calls."""
    data = None if body is None else json.dumps(body).encode()
    headers = {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json"}
    while True:
        try:
            request = urllib.request.Request(url, data, headers)
            with urllib.request.urlopen(request, timeout=30) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as error:
            if error.code != 429:
                raise
            time.sleep(int(error.headers.get("Retry-After", 60)))


def hello():
    """Tell the admin that this runs; "attention" with a "message" would ask for them."""
    known_as = call(f"{API}/hello", {"version": "example", "state": "ready"})
    print(f"Starr knows this service as {known_as['name']}.", flush=True)


def orders(since):
    """Every order after `since` (None: all), and where to continue."""
    found = []
    while True:
        page = call(WANTED if since is None else f"{WANTED}?since={since}")
        if page["version"] != VERSION:
            raise SystemExit(f"Starr speaks version {page['version']}, not {VERSION}.")
        found += page["orders"]
        since = page["next"]
        if not page["more"]:
            return found, since


def handle(order):
    """Your part goes here. This only says that the album was read."""
    answer = call(f"{WANTED}/{order['id']}/status", {"status": STATUS})
    # "open": go on. "arrived" and "withdrawn": stop, there is nothing left to do.
    print(f"{order['artist']} – {order['title']}: {answer['order']}", flush=True)


def main():
    since, full_at, greeted = None, time.monotonic(), False
    while True:
        try:
            if not greeted:
                hello()
                greeted = True
            # The whole list at the start and twice a day, else what is new.
            if time.monotonic() - full_at >= FULL_EVERY:
                since, full_at = None, time.monotonic()
            found, following = orders(since)
            for order in found:
                handle(order)
            # Only now: after an error the same albums come again.
            since = following
        except OSError as error:
            if isinstance(error, urllib.error.HTTPError) and error.code == 401:
                raise SystemExit("Starr does not accept the key.") from None
            print(f"Trying again: {error}", flush=True)
        if os.environ.get("ONCE"):
            return
        time.sleep(EVERY)


if __name__ == "__main__":
    main()
