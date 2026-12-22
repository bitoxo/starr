#!/usr/bin/env python3
"""Tests for scripts/changelog.py: `python3 scripts/changelog_test.py`."""

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import changelog  # noqa: E402

RELEASED = "## 0.1.0 — 2026-01-01 · First\n\n### Fixed\n- Old.\n"


class Changelog(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.folder = self.root / "changelog.d"
        self.folder.mkdir()
        (self.folder / "README.md").write_text("# Fragments\n")

    def run_script(self, command, text, **fragments):
        """Exit code and changelog after the command; `a_added="…"` is a.added.md."""
        (self.root / "CHANGELOG.md").write_text(text, encoding="utf-8")
        for name, content in fragments.items():
            name = name.replace("_", ".") + ".md"
            (self.folder / name).write_text(content, encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = changelog.main([command], self.root)
        return code, (self.root / "CHANGELOG.md").read_text(encoding="utf-8")

    def left(self):
        return sorted(p.name for p in self.folder.iterdir())

    def test_collects_under_the_headings_in_order_and_deletes_the_fragments(self):
        before = f"# Changelog\n\nIntro.\n\n## Unreleased\n\n### Fixed\n- One.\n\n{RELEASED}"
        code, text = self.run_script(
            "collect",
            before,
            b_fixed="- Three.\n",
            a_fixed="- Two „ä“.\n",
            z_security="- Safe.",
            c_added="- New.\n\n- Newer.\n",
        )
        self.assertEqual(code, 0)
        self.assertEqual(
            text,
            "# Changelog\n\nIntro.\n\n## Unreleased\n\n### Added\n- New.\n- Newer.\n\n"
            "### Fixed\n- One.\n- Two „ä“.\n- Three.\n\n### Security\n- Safe.\n\n" + RELEASED,
        )
        self.assertEqual(self.left(), ["README.md"])

    def test_other_headings_and_an_intro_stay(self):
        before = f"# C\n\n## Unreleased\n\nHello.\n\n### Known issues\n- Slow.\n\n{RELEASED}"
        _, text = self.run_script("collect", before, a_changed="- New.\n")
        self.assertEqual(
            text,
            "# C\n\n## Unreleased\n\nHello.\n\n### Changed\n- New.\n\n"
            "### Known issues\n- Slow.\n\n" + RELEASED,
        )

    def test_a_missing_unreleased_section_is_created_above_the_last_release(self):
        _, text = self.run_script("collect", f"# C\n\n{RELEASED}", a_removed="- Gone.\n")
        self.assertEqual(text, f"# C\n\n## Unreleased\n\n### Removed\n- Gone.\n\n{RELEASED}")

    def test_without_fragments_nothing_changes(self):
        before = f"# C\n\n\n## Unreleased\n{RELEASED}"
        self.assertEqual(self.run_script("collect", before), (0, before))

    def test_a_trailing_space_does_not_make_a_second_unreleased_section(self):
        _, text = self.run_script("collect", "# C\n\n## Unreleased \n", a_fixed="- One.\n")
        self.assertEqual(text, "# C\n\n## Unreleased\n\n### Fixed\n- One.\n")

    def test_hidden_files_are_ignored_and_other_encodings_named(self):
        (self.folder / ".DS_Store").write_bytes(b"\x00\xff")
        self.assertEqual(self.run_script("check", "# C\n")[0], 0)
        (self.folder / "a.fixed.md").write_bytes(b"- \xff\n")
        self.assertEqual(self.run_script("check", "# C\n")[0], 1)

    def test_check_changes_nothing(self):
        before = f"# C\n\n{RELEASED}"
        self.assertEqual(self.run_script("check", before, a_fixed="- One.\n"), (0, before))
        self.assertEqual(self.left(), ["README.md", "a.fixed.md"])

    def test_bad_fragments_fail_and_nothing_is_collected(self):
        before = f"# C\n\n{RELEASED}"
        for name, content in {
            "a_bug": "- One.\n",
            "a": "- One.\n",
            "A_fixed": "- One.\n",
            "b_fixed": "",
            "c_fixed": "No bullet.\n",
            "d_fixed": "- One\n  wrapped.\n",
        }.items():
            with self.subTest(name=name, content=content):
                result = self.run_script("collect", before, good_fixed="- Good.\n", **{name: content})
                self.assertEqual(result, (1, before))
                (self.folder / (name.replace("_", ".") + ".md")).unlink()
                self.assertEqual(self.left(), ["README.md", "good.fixed.md"])


if __name__ == "__main__":
    unittest.main()
