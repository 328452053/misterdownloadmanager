"""tools/installer/fetch_release.py's tries: which answers are tried again (a server error, a
rate limit sent as 429 or 403), how long it waits, the public address when the signed-in one is
refused or rate-limited, and which answers end the download at once. No network: the download is
replaced by made-up answers, and the waits are recorded instead of slept.

    python -I -m unittest discover -s tools/release/tests -v
"""

from __future__ import annotations

import email.message
import io
import sys
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "installer"))
import fetch_release  # noqa: E402


def http_error(code, headers=None, body=b""):
    h = email.message.Message()
    for k, v in (headers or {}).items():
        h[k] = v
    return urllib.error.HTTPError("https://api.github.com/x", code, "error", h, io.BytesIO(body))


class Run:
    """Calls fetch() with _once answering from a script: per call, (signed_in, answer)."""

    def __init__(self, test, answers, token="t0ken"):
        self.test, self.answers, self.token = test, list(answers), token
        self.calls, self.waits = [], []

    def _once(self, repo, tag, name, token):
        self.calls.append("signed-in" if token else "public")
        answer = self.answers.pop(0)
        if isinstance(answer, Exception):
            raise answer
        return answer

    def go(self):
        # Clearing and restoring os.environ can lose empty Git settings on Windows.
        # Give only the module under test a fake environment.
        env = {"GH_TOKEN": self.token} if self.token else {}
        with mock.patch.object(fetch_release, "os", environ=env), \
             mock.patch.object(fetch_release, "_once", self._once), \
             mock.patch.object(fetch_release.time, "sleep", self.waits.append), \
             mock.patch.object(fetch_release.time, "time", lambda: 1_000_000), \
             mock.patch("builtins.print"):
            return fetch_release.fetch("mozilla/dump_syms", "v2.3.9", "dump_syms.zip")


class LimitWait(unittest.TestCase):
    def test_plain_403_is_not_a_rate_limit(self):
        self.assertIsNone(fetch_release.limit_wait(403, {}, "Resource not accessible", 0))

    def test_secondary_limit_by_message(self):
        msg = "You have exceeded a secondary rate limit. Please wait a few minutes"
        self.assertEqual(fetch_release.limit_wait(403, {}, msg, 0), 0)

    def test_retry_after_is_kept(self):
        self.assertEqual(fetch_release.limit_wait(403, {"Retry-After": "60"}, "", 0), 60)

    def test_hourly_limit_waits_until_reset(self):
        h = {"X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "1000120"}
        self.assertEqual(fetch_release.limit_wait(403, h, "", 1_000_000), 121)

    def test_wait_is_capped(self):
        h = {"Retry-After": "3600"}
        self.assertEqual(fetch_release.limit_wait(429, h, "", 0), fetch_release.MAX_WAIT)

    def test_429_without_headers(self):
        self.assertEqual(fetch_release.limit_wait(429, {}, "", 0), 0)


class Fetch(unittest.TestCase):
    def test_the_fake_token_leaves_the_process_environment_alone(self):
        with mock.patch("os.putenv") as put, mock.patch("os.unsetenv") as unset:
            self.assertEqual(Run(self, [b"zip"]).go(), b"zip")
        self.assertFalse(put.called or unset.called, "the fetch test changed the process environment")

    def test_rate_limited_403_falls_back_to_the_public_address(self):
        # 12-07's release run: dump_syms answered 403 to the signed-in request and the job ended.
        run = Run(self, [http_error(403, {"X-RateLimit-Remaining": "0"}), b"zip"])
        self.assertEqual(run.go(), b"zip")
        self.assertEqual(run.calls, ["signed-in", "public"])
        self.assertEqual(run.waits, [])

    def test_rate_limit_everywhere_waits_as_asked_then_succeeds(self):
        limited = {"Retry-After": "45"}
        run = Run(self, [http_error(403, limited, b'{"message":"secondary rate limit"}'),
                         http_error(403, limited), b"zip"])
        self.assertEqual(run.go(), b"zip")
        self.assertEqual(run.calls, ["signed-in", "public", "signed-in"])
        self.assertEqual(run.waits, [45])

    def test_refused_signed_in_tries_public_once_then_stops(self):
        run = Run(self, [http_error(403, body=b'{"message":"Resource not accessible"}'),
                         http_error(404)])
        with self.assertRaises(SystemExit) as stop:
            run.go()
        self.assertIn("HTTP 403 (Resource not accessible)", str(stop.exception))
        self.assertEqual(run.waits, [])

    def test_not_found_without_token_stops_at_once(self):
        run = Run(self, [http_error(404)], token=None)
        with self.assertRaises(SystemExit):
            run.go()
        self.assertEqual(run.calls, ["public"])

    def test_server_error_is_tried_again(self):
        run = Run(self, [http_error(502), b"zip"])
        self.assertEqual(run.go(), b"zip")
        self.assertEqual(run.waits, [fetch_release.WAITS[0]])

    def test_dropped_connection_is_tried_again(self):
        run = Run(self, [urllib.error.URLError("reset"), b"zip"], token=None)
        self.assertEqual(run.go(), b"zip")
        self.assertEqual(run.calls, ["public", "public"])

    def test_gives_up_after_every_wait(self):
        n = len(fetch_release.WAITS) + 1
        run = Run(self, [http_error(503)] * n, token=None)
        with self.assertRaises(SystemExit) as stop:
            run.go()
        self.assertIn("gave up", str(stop.exception))
        self.assertEqual(run.waits, list(fetch_release.WAITS))


if __name__ == "__main__":
    unittest.main()
