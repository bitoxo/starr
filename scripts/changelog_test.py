#!/usr/bin/env python3
"""Tests for scripts/changelog.py: `python3 scripts/changelog_test.py`."""

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
import changelog  # noqa: E402

RELEASED = "## 0.1.0 — 2026-01-01 · First\n\n### Fixed\n- Old.\n"


class Changelog(unittest.TestCase):
    def setUp(self):
        # Git hooks and `git rebase --exec` set GIT_DIR: without this the
        # tests would commit into the real repository.
        clean = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env = mock.patch.dict(os.environ, clean, clear=True)
        env.start()
        self.addCleanup(env.stop)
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
            b_fixed="- **Three**: x.\n",
            a_fixed="- **Two „ä“**: x.\n",
            z_security="- **Safe**: x.",
            c_added="- **New**: x.\n\n- **Newer**: x.\n",
        )
        self.assertEqual(code, 0)
        self.assertEqual(
            text,
            "# Changelog\n\nIntro.\n\n## Unreleased\n\n### Added\n- **New**: x.\n- **Newer**: x.\n\n"
            "### Fixed\n- One.\n- **Two „ä“**: x.\n- **Three**: x.\n\n### Security\n- **Safe**: x.\n\n" + RELEASED,
        )
        self.assertEqual(self.left(), ["README.md"])

    def test_other_headings_and_an_intro_stay(self):
        before = f"# C\n\n## Unreleased\n\nHello.\n\n### Known issues\n- Slow.\n\n{RELEASED}"
        _, text = self.run_script("collect", before, a_changed="- **New**: x.\n")
        self.assertEqual(
            text,
            "# C\n\n## Unreleased\n\nHello.\n\n### Changed\n- **New**: x.\n\n"
            "### Known issues\n- Slow.\n\n" + RELEASED,
        )

    def test_a_missing_unreleased_section_is_created_above_the_last_release(self):
        _, text = self.run_script("collect", f"# C\n\n{RELEASED}", a_removed="- **Gone**: x.\n")
        self.assertEqual(text, f"# C\n\n## Unreleased\n\n### Removed\n- **Gone**: x.\n\n{RELEASED}")

    def test_without_fragments_nothing_changes(self):
        before = f"# C\n\n\n## Unreleased\n{RELEASED}"
        self.assertEqual(self.run_script("collect", before), (0, before))

    def test_a_trailing_space_does_not_make_a_second_unreleased_section(self):
        _, text = self.run_script("collect", "# C\n\n## Unreleased \n", a_fixed="- **One**: x.\n")
        self.assertEqual(text, "# C\n\n## Unreleased\n\n### Fixed\n- **One**: x.\n")

    def test_hidden_files_are_ignored_and_other_encodings_named(self):
        (self.folder / ".DS_Store").write_bytes(b"\x00\xff")
        self.assertEqual(self.run_script("check", "# C\n")[0], 0)
        (self.folder / "a.fixed.md").write_bytes(b"- \xff\n")
        self.assertEqual(self.run_script("check", "# C\n")[0], 1)

    def test_check_changes_nothing(self):
        before = f"# C\n\n{RELEASED}"
        self.assertEqual(self.run_script("check", before, a_fixed="- **One**: x.\n"), (0, before))
        self.assertEqual(self.left(), ["README.md", "a.fixed.md"])

    def test_bad_fragments_fail_and_nothing_is_collected(self):
        before = f"# C\n\n{RELEASED}"
        for name, content in {
            "a_bug": "- **One**: x.\n",
            "a": "- **One**: x.\n",
            "A_fixed": "- **One**: x.\n",
            "b_fixed": "",
            "c_fixed": "No bullet.\n",
            "d_fixed": "- **One**: x\n  wrapped.\n",
            "e_fixed": "- No name first.\n",
            "f_fixed": f"- **Long**: {'x ' * changelog.MAX_WORDS}\n",
            "g_fixed": "- **One**: a number (#80) in the middle.\n",
        }.items():
            with self.subTest(name=name, content=content):
                result = self.run_script("collect", before, good_fixed="- **Good**: x.\n", **{name: content})
                self.assertEqual(result, (1, before))
                (self.folder / (name.replace("_", ".") + ".md")).unlink()
                self.assertEqual(self.left(), ["README.md", "good.fixed.md"])

    def test_links_and_issue_numbers_do_not_count_as_words(self):
        words = "x " * (changelog.MAX_WORDS - 2)
        entry = f"- **One**: {words}[x](https://example.org/a#1). (#80, #81)\n"
        self.assertEqual(self.run_script("check", "# C\n", a_fixed=entry)[0], 0)

    def commit(self, subject):
        for args in (["init", "-q"], ["add", "-A"], ["commit", "-q", "--no-verify", "-m", subject]):
            who = ["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false"]
            subprocess.run(["git", *who, *args], cwd=self.root, check=True)

    def test_links_the_pull_requests_of_a_fragment_and_then_its_issues(self):
        fragment = self.folder / "a.added.md"
        fragment.write_text("- **Old**: an earlier change with the same slug.\n")
        self.commit("feat: old (#1)")
        fragment.unlink()
        self.commit("chore: release 0.1.0 (#2)")
        fragment.write_text("- **One**: x.\n")
        self.commit("feat: one (#12)")
        fragment.write_text("- **One**: y. (#7, #12)\n- **Two**: z.\n")
        self.commit("feat: more of (#7) one (#13)")

        code, text = self.run_script("collect", "# C\n")

        repo = "https://github.com/bitoxo/starr"
        pulls = f"[#12]({repo}/pull/12), [#13]({repo}/pull/13)"
        self.assertEqual(code, 0)
        self.assertEqual(
            text,
            "# C\n\n## Unreleased\n\n### Added\n"
            f"- **One**: y. ({pulls}, [#7]({repo}/issues/7))\n- **Two**: z. ({pulls})\n",
        )

    def test_a_fragment_without_a_pull_request_is_collected_with_its_issues(self):
        _, text = self.run_script("collect", "# C\n", a_fixed="- **One**: x. (#7)\n")
        self.assertIn("- **One**: x. ([#7](https://github.com/bitoxo/starr/issues/7))\n", text)

    def test_what_admins_must_know_comes_first(self):
        _, text = self.run_script(
            "collect", "# C\n", a_added="- **One**: x.\n", b_update="- **Quota**: x.\n"
        )
        self.assertIn("## Unreleased\n\n### Before you update\n- **Quota**: x.\n\n### Added\n", text)


if __name__ == "__main__":
    unittest.main()
