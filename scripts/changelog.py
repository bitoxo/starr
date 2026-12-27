#!/usr/bin/env python3
"""Changelog fragments (changelog.d/README.md).

    scripts/changelog.py check     names and content of the fragments are valid
    scripts/changelog.py collect   move them into "## Unreleased" of CHANGELOG.md,
                                   with links to their pull requests and issues

Tests: scripts/changelog_test.py. Standard library only.
"""

import re
import subprocess
import sys
from pathlib import Path

# Kinds and their headings in the order they appear in a release; any other
# heading that is already there (say "Known issues") stays behind them.
KINDS = {
    "update": "Before you update",
    "added": "Added",
    "changed": "Changed",
    "fixed": "Fixed",
    "removed": "Removed",
    "security": "Security",
}
HEADINGS = list(KINDS.values())
NAME = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*\.(%s)\.md" % "|".join(KINDS))
UNRELEASED = "## Unreleased"
REPO = "https://github.com/bitoxo/starr"

MAX_WORDS = 30  # per entry, without link addresses and issue numbers
MAX_RELEASE_WORDS = 300  # a goal for the whole release, not enforced
ISSUES = re.compile(r" \((#\d+(?:, #\d+)*)\)$")

# Written before entries had a name and a limit, collected by 0.16.0. Remove
# this once that release is on main.
OLD_STYLE = {
    "follow-jobs-many-artists.changed.md",
    "follow-jobs-many-artists.fixed.md",
    "follow-your-artists.added.md",
    "keep-mix-edition.added.md",
    "label-page-releases.fixed.md",
    "sound-analysis.added.md",
}


def count_words(entry):
    text = ISSUES.sub("", entry.removeprefix("- "))
    return len(re.sub(r"\]\([^)]*\)", "]", text).split())


def style_problem(entry):
    """What is wrong with an entry that is one line starting with '- ', or None."""
    if not re.match(r"- \*\*[^*]+\*\*: \S", entry):
        return "an entry starts with the thing it is about: '- **Name**: what is different.'"
    if (words := count_words(entry)) > MAX_WORDS:
        return (
            f"an entry has at most {MAX_WORDS} words, this one has {words}; "
            "leave details to the pull request or the documentation"
        )
    if re.search(r"(?<![\w/])#\d", ISSUES.sub("", entry)):
        return "issue numbers go at the very end, written like this: '… different. (#80, #81)'"
    return None


def pull_requests(root, path):
    """The numbers of the pull requests that wrote this fragment, oldest first.

    Every pull request is one squash commit whose subject ends in "(#123)".
    """
    log = subprocess.run(
        ["git", "log", "--no-renames", "--name-status", "--format=%x00%s", "--", str(path)],
        cwd=root,
        capture_output=True,
        encoding="utf-8",
    )
    numbers = []
    for commit in log.stdout.split("\0")[1:]:
        subject, _, status = commit.partition("\n")
        if match := re.search(r"\(#(\d+)\)$", subject):
            numbers.insert(0, match[1])
        # Whatever is older belongs to an earlier fragment of the same name.
        if status.strip().startswith("A"):
            break
    return numbers


def with_links(entry, pulls):
    """The entry with links to its pull requests and the issues it names."""
    match = ISSUES.search(entry)
    issues = re.findall(r"\d+", match[1]) if match else []
    links = [f"[#{n}]({REPO}/pull/{n})" for n in pulls]
    links += [f"[#{n}]({REPO}/issues/{n})" for n in issues if n not in pulls]
    return ISSUES.sub("", entry) + (f" ({', '.join(links)})" if links else "")


def read_fragments(folder):
    """The fragments as (path, heading, lines), sorted by name, and what is wrong."""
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
        if path.name not in OLD_STYLE:
            wrong = dict.fromkeys(filter(None, map(style_problem, lines)))
            if wrong:
                problems += [f"{path.name}: {problem}" for problem in wrong]
                continue
        fragments.append((path, KINDS[match[1]], lines))
    return fragments, problems


def merge(changelog, entries):
    """The changelog with entries (heading, lines) added to the Unreleased section."""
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
    for heading, new in entries:
        body = next((body for name, body in sections if name == heading), None)
        if body is None:
            body = []
            sections.append((heading, body))
        while body and not body[-1]:
            body.pop()
        body.extend(new)
    intro, *sections = sections
    sections.sort(key=lambda s: HEADINGS.index(s[0]) if s[0] in HEADINGS else len(HEADINGS))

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
    if args == ["check"]:
        print(f"changelog.d: {len(fragments)} fragment(s) ok")
        return 0
    entries = []
    for path, heading, lines in fragments:
        pulls = pull_requests(root, path)
        if not pulls:
            print(f"{path.name}: no pull request found, add its link by hand", file=sys.stderr)
        entries.append((heading, [with_links(line, pulls) for line in lines]))
    if entries:
        changelog = root / "CHANGELOG.md"
        merged = merge(changelog.read_text(encoding="utf-8"), entries)
        changelog.write_text(merged, encoding="utf-8")
        for path, _, _ in fragments:
            path.unlink()
    words = sum(count_words(line) for _, _, lines in fragments for line in lines)
    print(
        f"changelog.d: {len(fragments)} fragment(s) with {words} words collected "
        f"(goal for the whole release, intro included: at most {MAX_RELEASE_WORDS})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
