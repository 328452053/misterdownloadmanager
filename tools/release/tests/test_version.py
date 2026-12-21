"""tools/release/version.py against tools/release/version-cases.json (the same table crates/version
and the extension's displayVersion are tested against), and its `set` and `check --tag`.

    python -I -m unittest discover -s tools/release/tests -v
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import version  # noqa: E402

CASES = json.loads((HERE.parent / "version-cases.json").read_text("utf-8"))
AMO = re.compile(r"^(0|[1-9][0-9]{0,8})([.](0|[1-9][0-9]{0,8})){0,3}$")


def dpkg_cmp(a: str, b: str) -> int:
    """Debian's version order (dpkg's verrevcmp, for versions without an epoch or a revision):
    non-digits by character, `~` before everything (even the end), letters before other signs;
    then digits by value."""
    def order(c: str) -> int:
        if c == "~":
            return -1
        if c.isdigit():
            return 0
        if c.isalpha():
            return ord(c)
        return ord(c) + 256

    i = j = 0
    while i < len(a) or j < len(b):
        diff = 0
        while (i < len(a) and not a[i].isdigit()) or (j < len(b) and not b[j].isdigit()):
            ac = order(a[i]) if i < len(a) and not a[i].isdigit() else 0
            bc = order(b[j]) if j < len(b) and not b[j].isdigit() else 0
            if ac != bc:
                return ac - bc
            i += 1
            j += 1
        while i < len(a) and a[i] == "0":
            i += 1
        while j < len(b) and b[j] == "0":
            j += 1
        while i < len(a) and a[i].isdigit() and j < len(b) and b[j].isdigit():
            if not diff:
                diff = ord(a[i]) - ord(b[j])
            i += 1
            j += 1
        if i < len(a) and a[i].isdigit():
            return 1
        if j < len(b) and b[j].isdigit():
            return -1
        if diff:
            return diff
    return 0


def rpm_cmp(a: str, b: str) -> int:
    """RPM's version order (rpmvercmp, RPM 4.10 and later): `~` sorts before anything, even the
    end; then segments of digits (by value) or letters, digits newer than letters."""
    if a == b:
        return 0
    i = j = 0
    while i < len(a) or j < len(b):
        while i < len(a) and not a[i].isalnum() and a[i] != "~":
            i += 1
        while j < len(b) and not b[j].isalnum() and b[j] != "~":
            j += 1
        at, bt = i < len(a) and a[i] == "~", j < len(b) and b[j] == "~"
        if at or bt:
            if not at:
                return 1
            if not bt:
                return -1
            i += 1
            j += 1
            continue
        if i >= len(a) or j >= len(b):
            break
        digits = a[i].isdigit()
        si, sj = i, j
        if digits:
            while i < len(a) and a[i].isdigit():
                i += 1
            while j < len(b) and b[j].isdigit():
                j += 1
        else:
            while i < len(a) and a[i].isalpha():
                i += 1
            while j < len(b) and b[j].isalpha():
                j += 1
        sa, sb = a[si:i], b[sj:j]
        if not sb:
            return 1 if digits else -1
        if digits:
            sa, sb = sa.lstrip("0"), sb.lstrip("0")
            if len(sa) != len(sb):
                return 1 if len(sa) > len(sb) else -1
        if sa != sb:
            return 1 if sa > sb else -1
    if i >= len(a) and j >= len(b):
        return 0
    return -1 if i >= len(a) else 1


def numbers(v: str) -> tuple[int, ...]:
    n = [int(p) for p in v.split(".")]
    return tuple(n + [0] * (4 - len(n)))


class Forms(unittest.TestCase):
    def test_every_row(self):
        for row in CASES["rows"]:
            forms = version.Version(row["v"]).forms()
            for form in version.FORMS:
                self.assertEqual(forms[form], row[form], f"{row['v']} {form}")
            self.assertRegex(forms["addon"], AMO, "addons.mozilla.org's rule")
            self.assertTrue(all(int(p) <= 65535 for p in forms["addon"].split(".")), "Chrome's")
            self.assertTrue(all(int(p) <= 65535 for p in forms["win4"].split(".")), "Windows'")
            self.assertEqual(version.decode_addon(forms["addon"]), row["display"])

    def test_others_are_refused(self):
        for s in CASES["invalid"]:
            with self.assertRaises(ValueError, msg=repr(s)):
                version.Version(s)

    def test_newer(self):
        for a, b, want in CASES["newer"]:
            self.assertEqual(version.newer(a, b), want, f"newer({a}, {b})")

    def test_the_orders_hold_in_every_form(self):
        for chain in CASES["order"]:
            forms = [version.Version(v).forms() for v in chain]
            for i, a in enumerate(forms):
                self.assertEqual(version.decode_addon(a["addon"]), a["display"])
                for j, b in enumerate(forms):
                    later = i > j
                    pair = f"{a['display']} / {b['display']}"
                    self.assertEqual(version.newer(a["display"], b["display"]), later, pair)
                    self.assertEqual(numbers(a["addon"]) > numbers(b["addon"]), later, f"addon {pair}")
                    self.assertEqual(numbers(a["win4"]) > numbers(b["win4"]), later, f"win4 {pair}")
                    self.assertEqual(dpkg_cmp(a["deb"], b["deb"]) > 0, later, f"deb {pair}")
                    self.assertEqual(rpm_cmp(a["rpm"], b["rpm"]) > 0, later, f"rpm {pair}")

    def test_the_comparisons_know_tilde(self):
        # The two package managers' own documented examples.
        self.assertLess(dpkg_cmp("1.0~rc1", "1.0"), 0)
        self.assertLess(dpkg_cmp("1.0~~", "1.0~"), 0)
        self.assertGreater(dpkg_cmp("1.0-pre", "1.0"), 0, "why the package isn't 0.6.0-pre.1")
        self.assertLess(rpm_cmp("1.0~rc1", "1.0"), 0)
        self.assertLess(rpm_cmp("1.0~rc1", "1.0~rc2"), 0)
        self.assertGreater(rpm_cmp("1.0~rc10", "1.0~rc2"), 0)


def tree(root: Path, cargo: str, locked: str) -> None:
    (root / "crates" / "a").mkdir(parents=True)
    (root / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\n'
        f'version = "{cargo}"\nedition = "2024"\n\n[workspace.dependencies]\n'
        'x = { version = "1.0.0" }\n', "utf-8", newline="\n")
    (root / "crates" / "a" / "Cargo.toml").write_text(
        '[package]\nname = "mdm-a"\nversion.workspace = true\n', "utf-8", newline="\n")
    (root / "Cargo.lock").write_text(
        f'[[package]]\nname = "mdm-a"\nversion = "{locked}"\n\n'
        '[[package]]\nname = "x"\nversion = "1.0.0"\n', "utf-8", newline="\n")


class SetAndCheck(unittest.TestCase):
    def test_the_repository_is_right(self):
        self.assertEqual(version.check(version.ROOT, None), [])

    def test_set_changes_one_line(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-pre.1", "0.6.0-pre.1")
            before = (root / "Cargo.toml").read_text("utf-8").splitlines()
            self.assertEqual(version.set_version(root, "0.6.0", lock=False), "0.6.0")
            after = (root / "Cargo.toml").read_text("utf-8").splitlines()
            changed = [(a, b) for a, b in zip(before, after) if a != b]
            self.assertEqual(changed, [('version = "0.6.0-pre.1"', 'version = "0.6.0"')])
            self.assertEqual(len(before), len(after))
            with self.assertRaises(ValueError):
                version.set_version(root, "0.6.0-pre", lock=False)

    def test_version_after_other_fields_in_the_same_table(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            path = root / "Cargo.toml"
            before = (b'[workspace.package]\r\nauthors = ["Example"]\r\n\r\n# Release\r\n'
                      b'version = "0.6.0"\r\n[workspace.dependencies.example]\r\nversion = "1.2.3"\r\n')
            path.write_bytes(before)
            self.assertEqual(version.source(root), "0.6.0")
            version.set_version(root, "0.6.1", lock=False)
            self.assertEqual(path.read_bytes(), before.replace(b"0.6.0", b"0.6.1"))

    def test_missing_workspace_version_never_uses_a_later_table(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            path = root / "Cargo.toml"
            before = (b'[workspace.package]\r\nedition = "2024"\r\n'
                      b'  [workspace.dependencies.example]\r\nversion = "1.2.3"\r\n')
            path.write_bytes(before)
            with self.assertRaisesRegex(SystemExit, "no .* version in Cargo.toml"):
                version.source(root)
            with patch("subprocess.run") as run, self.assertRaisesRegex(SystemExit, "no .* version in Cargo.toml"):
                version.set_version(root, "0.6.1")
            run.assert_not_called()
            self.assertEqual(path.read_bytes(), before)

    def test_failed_cargo_update_restores_the_original_manifest(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-pre.1", "0.6.0-pre.1")
            path = root / "Cargo.toml"
            before = path.read_bytes().replace(b"\n", b"\r\n") + b"# local edit\r\n"
            for error in (FileNotFoundError(), subprocess.CalledProcessError(101, "cargo"), KeyboardInterrupt()):
                with self.subTest(error=error), patch("subprocess.run", side_effect=error):
                    path.write_bytes(before)
                    with self.assertRaises(type(error)):
                        version.set_version(root, "0.6.0")
                    self.assertEqual(path.read_bytes(), before)

    def test_failed_update_leaves_a_concurrent_manifest_edit_alone(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-pre.1", "0.6.0-pre.1")
            path = root / "Cargo.toml"

            def edit_then_fail(*args, **kwargs):
                path.write_bytes(path.read_bytes() + b"# another edit\n")
                raise subprocess.CalledProcessError(101, "cargo")

            with patch("subprocess.run", side_effect=edit_then_fail), self.assertRaises(subprocess.CalledProcessError):
                version.set_version(root, "0.6.0")
            self.assertTrue(path.read_bytes().endswith(b"# another edit\n"))

    def test_successful_cargo_update_keeps_the_new_version(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-pre.1", "0.6.0-pre.1")
            with patch("subprocess.run") as run:
                version.set_version(root, "0.6.0")
            run.assert_called_once_with(["cargo", "update", "--workspace", "--offline"], cwd=root, check=True)
            self.assertEqual(version.source(root), "0.6.0")

    def test_check(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0", "0.6.0")
            self.assertEqual(version.check(root, None), [])
            self.assertEqual(version.check(root, "v0.6.0"), [])
            for tag in ("v0.6.1", "v0.6.0-pre.1", "0.6.0", "v0.6.0-rc.1", "v0.6"):
                self.assertTrue(version.check(root, tag), f"{tag} accepted for 0.6.0")
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-pre.1", "0.6.0-pre.1")
            self.assertEqual(version.check(root, None), [], "main's own version is fine untagged")
            for tag in ("v0.6.0-pre.1", "v0.6.0"):
                errors = version.check(root, tag)
                self.assertTrue(errors, f"{tag} accepted while Cargo.toml says 0.6.0-pre.1")
            self.assertIn("never released", " ".join(version.check(root, "v0.6.0-pre.1")))
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0", "0.5.2")
            self.assertIn("Cargo.lock", " ".join(version.check(root, None)), "a lock file left behind")
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            tree(root, "0.6.0-rc.1", "0.6.0-rc.1")
            self.assertIn("Cargo.toml", " ".join(version.check(root, None)), "a format MDM doesn't use")


if __name__ == "__main__":
    unittest.main()
