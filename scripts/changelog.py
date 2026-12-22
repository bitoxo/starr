#!/usr/bin/env python3
"""Changelog fragments (changelog.d/README.md).

    scripts/changelog.py check     names and content of the fragments are valid
    scripts/changelog.py collect   move them into "## Unreleased" of CHANGELOG.md

Tests: scripts/changelog_test.py. Standard library only.
"""

import re
import sys
from pathlib import Path

# Headings in the order they appear in a release; any other heading that is
# already there (say "Known issues") stays behind them.
KINDS = ["Added", "Changed", "Fixed", "Removed", "Security"]
NAME = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*\.(%s)\.md" % "|".join(k.lower() for k in KINDS))
UNRELEASED = "## Unreleased"


def read_fragments(folder):
    """The fragments as (path, kind, lines), sorted by name, and what is wrong."""
    fragments, problems = [], []
    for path in sorted(folder.iterdir()):
        # Hidden files are the desktop's or an editor's (.DS_Store, .swp).
        if path.name == "README.md" or path.name.startswith("."):
            continue
        match = NAME.fullmatch(path.name)
        if not match:
            problems.append(f"{path.name}: the name must be <slug>.<kind>.md, see README.md")
            continue
        try:
            text = path.read_text(encoding="utf-8-sig")
        except UnicodeDecodeError:
            problems.append(f"{path.name}: not UTF-8")
            continue
        lines = [line.rstrip() for line in text.splitlines()]
        lines = [line for line in lines if line]
        if not lines or any(not re.match(r"- \S", line) for line in lines):
            problems.append(f"{path.name}: every entry must be one line starting with '- '")
            continue
        fragments.append((path, match[1].capitalize(), lines))
    return fragments, problems


def merge(changelog, entries):
    """The changelog with entries (kind, lines) added to the Unreleased section."""
    lines = changelog.splitlines()
    lines = [UNRELEASED if line.rstrip() == UNRELEASED else line for line in lines]
    releases = [i for i, line in enumerate(lines) if line.startswith("## ")]
    if UNRELEASED in lines:
        start = lines.index(UNRELEASED)
        end = next((i for i in releases if i > start), len(lines))
    else:
        start = end = releases[0] if releases else len(lines)

    # sections[0] is the text between "## Unreleased" and the first heading.
    sections = [(None, [])]
    for line in lines[start + 1 : end]:
        if line.startswith("### "):
            sections.append((line[4:].strip(), []))
        else:
            sections[-1][1].append(line)
    for kind, new in entries:
        body = next((body for name, body in sections if name == kind), None)
        if body is None:
            body = []
            sections.append((kind, body))
        while body and not body[-1]:
            body.pop()
        body.extend(new)
    intro, *sections = sections
    sections.sort(key=lambda s: KINDS.index(s[0]) if s[0] in KINDS else len(KINDS))

    blocks = [UNRELEASED, "\n".join(intro[1]).strip("\n")]
    blocks += ["\n".join([f"### {name}", *body]).rstrip("\n") for name, body in sections]
    before, after = "\n".join(lines[:start]).rstrip("\n"), "\n".join(lines[end:])
    return "\n\n".join(b for b in [before, *blocks, after] if b) + "\n"


def main(args, root=Path(__file__).resolve().parent.parent):
    if args not in (["check"], ["collect"]):
        print(__doc__, file=sys.stderr)
        return 2
    fragments, problems = read_fragments(root / "changelog.d")
    if problems:
        print("changelog.d:", *problems, sep="\n  ", file=sys.stderr)
        return 1
    if args == ["collect"] and fragments:
        changelog = root / "CHANGELOG.md"
        text = changelog.read_text(encoding="utf-8")
        merged = merge(text, [(kind, lines) for _, kind, lines in fragments])
        changelog.write_text(merged, encoding="utf-8")
        for path, _, _ in fragments:
            path.unlink()
    print(f"changelog.d: {len(fragments)} fragment(s) {'collected' if args == ['collect'] else 'ok'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
