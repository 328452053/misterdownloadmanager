"""The site reads Git history once, even when there are no dates for the sitemap."""
import io
import runpy
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch


class GitDatesTest(unittest.TestCase):
    def setUp(self):
        # build.py looks up the current release at import time.
        with patch("urllib.request.urlopen", return_value=io.BytesIO(b'{"tag_name":"v0.5.2"}')):
            self.dates = runpy.run_path(str(Path(__file__).resolve().parents[1] / "build.py"))["git_dates"]

    def test_shallow_checkout_is_probed_once(self):
        with patch("subprocess.run", return_value=CompletedProcess([], 0, "true\n")) as run:
            self.assertEqual(self.dates(), {})
            self.assertEqual(self.dates(), {})
            run.assert_called_once()

    def test_missing_git_is_tried_once(self):
        with patch("subprocess.run", side_effect=FileNotFoundError) as run:
            self.assertEqual(self.dates(), {})
            self.assertEqual(self.dates(), {})
            run.assert_called_once()

    def test_full_history_keeps_first_and_last_dates(self):
        log = "\x002026-12-02\ndocs/a.md\n\x002026-12-01\ndocs/a.md\n"
        answers = [CompletedProcess([], 0, text) for text in ("false\n", log, "")]
        with patch("subprocess.run", side_effect=answers) as run:
            for _ in range(2):
                self.assertEqual(self.dates(), {"docs/a.md": ("2026-12-01", "2026-12-02")})
            self.assertEqual(run.call_count, 3)
