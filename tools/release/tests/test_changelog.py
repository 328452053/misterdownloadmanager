"""tools/release/changelog.py: the changelog's fragments (changes/, one file per change), put
together in CHANGELOG.md's [Unreleased], released into a version's section, and adopted from
entries written in CHANGELOG.md. The shared cases (changelog-cases.json) are release-meta.mjs's
too. Run: python3 -m unittest discover -s tools/release/tests -v
"""

from __future__ import annotations

import io
import json
import re
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
import changelog  # noqa: E402

CASES = json.loads((HERE.parent / "changelog-cases.json").read_text("utf-8"))
LOG = CASES["changelog"]


def repo(d: str, fragments: dict[str, str], log: str = LOG) -> Path:
    root = Path(d)
    (root / "changes").mkdir()
    (root / "CHANGELOG.md").write_bytes(log.encode("utf-8"))
    for name, text in fragments.items():
        (root / "changes" / name).write_bytes(text.encode("utf-8"))
    return root


def run(*argv: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        code = changelog.main(list(argv))
    return code, out.getvalue(), err.getvalue()


class SharedCases(unittest.TestCase):
    """changelog-cases.json: the same results release-meta.mjs must give."""

    def test_cases(self):
        for case in CASES["cases"]:
            with self.subTest(case["name"]), tempfile.TemporaryDirectory() as d:
                log = case.get("changelog", LOG)
                root = repo(d, case["fragments"], log)
                if "error" in case:
                    with self.assertRaises(changelog.FragmentError) as e:
                        changelog.unreleased(log, changelog.read_fragments(root))
                    self.assertIn(case["error"], str(e.exception))
                else:
                    got = changelog.unreleased(log, changelog.read_fragments(root))
                    self.assertEqual(got, case["unreleased"])
                    # The whole file reads the same section, and keeps everything around it.
                    whole = changelog.assemble(log, changelog.read_fragments(root))
                    m = re.search(r"(?ms)^## \[Unreleased\].*?(?=^## |\Z)", whole)
                    self.assertEqual(m.group(0).rstrip("\n") + "\n", case["unreleased"])
                    self.assertEqual(whole.replace(m.group(0), ""), log.replace(
                        re.search(r"(?ms)^## \[Unreleased\].*?(?=^## |\Z)", log).group(0), ""))


class Assemble(unittest.TestCase):
    def test_empty_or_missing_folder(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "CHANGELOG.md").write_text(LOG, encoding="utf-8")
            self.assertEqual(changelog.read_fragments(root), [])  # no changes/ at all
            (root / "changes").mkdir()
            (root / "changes" / "README.md").write_text("# How to add a change\n", encoding="utf-8")
            self.assertEqual(changelog.read_fragments(root), [])  # its README isn't one
            self.assertEqual(changelog.assemble(LOG, []), LOG)

    def test_every_bad_fragment_is_named_at_once(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, {"a.md": "### Fixes\n\n- x\n", "b.md": "### Fixed\n\n- x\n",
                            "c.md": "- y\n"})
            (root / "changes" / "sub").mkdir()
            (root / "changes" / "d.md").write_bytes(b"### Fixed\n\n- \xff\n")
            with self.assertRaises(changelog.FragmentError) as e:
                changelog.read_fragments(root)
            msg = str(e.exception)
            for part in ("changes/a.md:1:", "changes/c.md:1:", "changes/sub: a folder",
                         "changes/d.md: not UTF-8"):
                self.assertIn(part, msg)
            self.assertNotIn("changes/b.md", msg)

    def test_crlf_changelog_keeps_its_line_ends(self):
        log = LOG.replace("\n", "\r\n")
        got = changelog.assemble(log, [changelog.parse_fragment("a.md", "### Added\n\n- A.\n")])
        self.assertNotIn("\n", got.replace("\r\n", ""))
        self.assertIn("### Added\r\n\r\n- A.\r\n\r\n## [0.1.0]", got)


class Check(unittest.TestCase):
    def test_good_tree(self):
        with tempfile.TemporaryDirectory() as d:
            repo(d, {"a.md": "### Added\n\n- A.\n"})
            code, out, _ = run("--root", d, "check")
            self.assertEqual(code, 0)
            self.assertIn("1 fragment(s)", out)

    def test_entry_written_in_the_changelog_and_a_bad_fragment(self):
        with tempfile.TemporaryDirectory() as d:
            log = LOG.replace("next version.\n", "next version.\n\n### Fixed\n\n- Written here.\n")
            repo(d, {"a.md": "### Added\n\n- A.\n- B.\n"}, log)
            errors = changelog.check(Path(d))
            self.assertEqual(len(errors), 3, errors)
            self.assertIn("changes/a.md:4: a second entry; one change per file", errors[0])
            # The line numbers are CHANGELOG.md's own.
            lines = log.split("\n")
            self.assertEqual(lines[8], "### Fixed")
            self.assertTrue(errors[1].startswith("CHANGELOG.md:9: an entry written in [Unreleased]"))
            self.assertTrue(errors[2].startswith("CHANGELOG.md:11:"))
            code, _, err = run("--root", d, "check")
            self.assertEqual(code, 1)
            self.assertIn("error: CHANGELOG.md:11:", err)


class Release(unittest.TestCase):
    FRAGMENTS = {"b.md": "### Fixed\n\n- Fix B.\n", "a.md": "### Added\n\n- Add A.\n",
                 "c.md": "### Fixed\n\n- Fix C.\n  wrapped.\n"}

    def test_fragments_become_the_version_and_are_deleted(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, self.FRAGMENTS)
            (root / "changes" / "README.md").write_text("# How\n", encoding="utf-8")
            code, out, err = run("--root", d, "release", "0.2.0", "--date", "2026-12-24",
                                 "--summary", "A small release.")
            self.assertEqual((code, err), (0, ""))
            self.assertIn("## [0.2.0] - 2026-12-24, 3 entries (Added, Fixed); 3 file(s) deleted", out)
            self.assertEqual((root / "CHANGELOG.md").read_text("utf-8"), (
                "# Changelog\n\nA note on top.\n\n## [Unreleased]\n\n"
                "These changes come in the next version.\n\n"
                "## [0.2.0] - 2026-12-24\n\nA small release.\n\n"
                "### Added\n\n- Add A.\n\n### Fixed\n\n- Fix B.\n- Fix C.\n  wrapped.\n\n"
                "## [0.1.0] - 2026-01-01\n\n### Added\n\n- The first version.\n"))
            self.assertEqual(sorted(p.name for p in (root / "changes").iterdir()), ["README.md"])
            # Nothing left: [Unreleased] reads its note alone, and a second release refuses.
            self.assertEqual(changelog.unreleased((root / "CHANGELOG.md").read_text("utf-8"), []),
                             "## [Unreleased]\n\nThese changes come in the next version.\n")
            code, _, err = run("--root", d, "release", "0.2.1", "--date", "2026-12-25")
            self.assertEqual(code, 1)
            self.assertIn("nothing to release", err)

    def test_refusals_change_nothing(self):
        cases = [
            (("0.2.0-pre.1",), {}, "a pre-release is never released"),
            (("0.1.0",), {}, "already has `## [0.1.0]`"),
            (("v0.2.0",), {}, "isn't a version MDM uses"),
            (("0.2.0", "--date", "24.12.2026"), {}, "YYYY-MM-DD"),
            (("0.2.0",), {"bad.md": "### Fixes\n\n- x\n"}, "changes/bad.md:1:"),
        ]
        for args, extra, words in cases:
            with self.subTest(args=args), tempfile.TemporaryDirectory() as d:
                root = repo(d, {**self.FRAGMENTS, **extra})
                before = (root / "CHANGELOG.md").read_bytes()
                code, _, err = run("--root", d, "release", *args)
                self.assertEqual(code, 1)
                self.assertIn(words, err)
                self.assertEqual((root / "CHANGELOG.md").read_bytes(), before)
                self.assertEqual(len(list((root / "changes").iterdir())), 3 + len(extra))


class Adopt(unittest.TestCase):
    LOG = ("# Changelog\n\n## [Unreleased]\n\nThese changes come in version 0.2.0.\n\n"
           "### Added\n\n- **Café: a new thing** (#1): more.\n  wrapped\n  - sub\n\n  para\n"
           "- Second added, no bold title here at all, long words.\n\n"
           "### Fixed\n\n- **A fix**: x.\n\n"
           "### Added\n\n- **Café: a new thing** (#1): more.\n  wrapped\n  - sub\n\n  para\n"
           "- Late addition.\n\n\n"
           "## [0.1.0] - 2026-01-01\n\n- Old.\n")

    def test_numbered_round_trip_drops_only_doubles(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, {}, self.LOG)
            code, out, _ = run("--root", d, "adopt", "--number")
            self.assertEqual(code, 0)
            self.assertIn("4 fragment(s) written in changes/, 1 doubled entry dropped", out)
            names = sorted(p.name for p in (root / "changes").iterdir())
            self.assertEqual(names, ["001-cafe-a-new-thing.md",
                                     "002-second-added-no-bold-title-here-at-all.md",
                                     "003-a-fix.md", "005-late-addition.md"])
            self.assertEqual((root / "changes" / names[0]).read_text("utf-8"),
                             "### Added\n\n- **Café: a new thing** (#1): more.\n  wrapped\n"
                             "  - sub\n\n  para\n")
            log = (root / "CHANGELOG.md").read_text("utf-8")
            self.assertEqual(log, "# Changelog\n\n## [Unreleased]\n\nThese changes come in "
                                  "version 0.2.0.\n\n## [0.1.0] - 2026-01-01\n\n- Old.\n")
            self.assertEqual(changelog.check(root), [])
            # Put back together: each section once, its entries in their first order.
            self.assertEqual(changelog.unreleased(log, changelog.read_fragments(root)), (
                "## [Unreleased]\n\nThese changes come in version 0.2.0.\n\n"
                "### Added\n\n- **Café: a new thing** (#1): more.\n  wrapped\n  - sub\n\n  para\n"
                "- Second added, no bold title here at all, long words.\n- Late addition.\n\n"
                "### Fixed\n\n- **A fix**: x.\n"))

    def test_named_after_the_title_beside_existing_fragments(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, {"a-fix.md": "### Fixed\n\n- Something else.\n"},
                        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- **A fix**: x.\n"
                        "- Something else.\n")
            code, out, _ = run("--root", d, "adopt")
            self.assertEqual(code, 0)
            self.assertIn("dropped, already in changes/: - Something else.", out)
            self.assertEqual(sorted(p.name for p in (root / "changes").iterdir()),
                             ["a-fix-2.md", "a-fix.md"])

    def test_readme_title_preserves_the_instructions_and_the_entry(self):
        with tempfile.TemporaryDirectory() as d:
            entry = "- **README**: updated installation steps."
            root = repo(d, {"README.md": "# Instructions\n"},
                        f"# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n{entry}\n")
            self.assertEqual(run("--root", d, "adopt")[0], 0)
            self.assertEqual((root / "changes" / "README.md").read_text("utf-8"), "# Instructions\n")
            self.assertEqual(changelog.read_fragments(root), [changelog.Fragment("readme-2.md", "Fixed", entry)])

    def test_text_it_cannot_place(self):
        for body, words in (("- Before any heading.\n", "before any section's heading"),
                            ("### Fixes\n\n- x\n", "isn't a section a fragment can have"),
                            ("### Fixed\n\nloose words\n", "isn't an entry")):
            with self.subTest(body=body), tempfile.TemporaryDirectory() as d:
                root = repo(d, {}, "# Changelog\n\n## [Unreleased]\n\n" + body)
                code, _, err = run("--root", d, "adopt")
                self.assertEqual(code, 1)
                self.assertIn(words, err)
                self.assertEqual(list((root / "changes").iterdir()), [])


class New(unittest.TestCase):
    def test_readme_is_reserved_even_in_an_empty_folder(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, {})
            self.assertEqual(run("--root", d, "new", "Fixed", "--name", "README")[0], 0)
            self.assertEqual([p.name for p in changelog.fragment_paths(root)], ["README-2.md"])

    def test_named_by_hand_never_over_another(self):
        with tempfile.TemporaryDirectory() as d:
            root = repo(d, {"fix-x.md": "### Fixed\n\n- X.\n"})
            code, out, _ = run("--root", d, "new", "fixed", "--name", "fix-x")
            self.assertEqual(code, 0)
            self.assertTrue(out.startswith("changes/fix-x-2.md:"))
            self.assertEqual((root / "changes" / "fix-x-2.md").read_text("utf-8"), "### Fixed\n\n- \n")
            # Unfilled, it fails the check until the entry is written.
            self.assertTrue(any("fix-x-2.md:3:" in e for e in changelog.check(root)))
            code, _, err = run("--root", d, "new", "Fixes", "--name", "y")
            self.assertEqual(code, 1)
            self.assertIn("no section 'Fixes'", err)


class Repository(unittest.TestCase):
    def test_this_repository_reads(self):
        self.assertEqual(changelog.check(ROOT), [])


if __name__ == "__main__":
    unittest.main()
