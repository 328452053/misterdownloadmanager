"""tools/website/translate_site.py and site_complete_check.py: a run never drops a translation the
English site still shows when its build couldn't read GitHub; the name check takes a translation
that names a thing once or says "it", and refuses a name missing, translated or spelled in another
script; the completeness check lists what a language lacks.

    python -I -m unittest discover -s tools/website/tests -v
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))
import sitei18n as si  # noqa: E402
import translate_site as ts  # noqa: E402

PAGE = """<!DOCTYPE html><html lang="en"><head><title>A page</title></head>
<body><main><h1>A page</h1><p>{body}</p></main></body></html>"""


class BuildSaysWhatItLeftOut(unittest.TestCase):
    """build.py, with GitHub out of reach: it names what its pages lack (the cause of #3483's run
    dropping "32-bit Windows", "Thanks to" and the Android rows from every language)."""

    def test_gaps_without_github(self):
        # A local build: on GitHub's runners (GITHUB_ACTIONS) build.py stops instead when it can't
        # read the latest release, which is what a deploy must do.
        env = {k: v for k, v in os.environ.items()
               if k not in ("MDM_SITE_RELEASED", "GITHUB_TOKEN", "GH_TOKEN", "NO_PROXY", "no_proxy",
                            "GITHUB_ACTIONS")}
        # A proxy nobody listens on: every request to GitHub fails at once, as with no network.
        env.update(HTTPS_PROXY="http://127.0.0.1:9", HTTP_PROXY="http://127.0.0.1:9",
                   https_proxy="http://127.0.0.1:9", http_proxy="http://127.0.0.1:9")
        code = "import json, build; build.load_crew(); print(json.dumps(getattr(build, 'GAPS', None)))"
        r = subprocess.run([sys.executable, "-c", code], cwd=HERE, env=env, capture_output=True,
                           text=True, encoding="utf-8", timeout=300)
        self.assertEqual(r.returncode, 0, r.stderr[-2000:])
        gaps = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(gaps, ["the latest release's files", "the contributors", "the maintainer's profile"],
                         f"build.py's GAPS: {gaps!r}")


class ReleasesListGap(unittest.TestCase):
    """build.py: the people read but the releases list not (a failed page mid-read) is a gap too:
    the News page's thanks and "since version <x1/>" go from that build."""

    def test_releases_alone(self):
        env = {k: v for k, v in os.environ.items()
               if k not in ("MDM_SITE_RELEASED", "GITHUB_TOKEN", "GH_TOKEN", "GITHUB_ACTIONS")}
        env.update(HTTPS_PROXY="http://127.0.0.1:9", HTTP_PROXY="http://127.0.0.1:9",
                   https_proxy="http://127.0.0.1:9", http_proxy="http://127.0.0.1:9")
        code = ("import json, build, contributors\n"
                "contributors.maintainer = lambda: {'login': 'm', 'name': 'M', 'avatar': '', 'profile': ''}\n"
                "contributors.everyone = lambda: [{'login': 'someone'}]\n"
                "contributors.releases = lambda: None\n"
                "build.GAPS.clear(); build.load_crew(); print(json.dumps(build.GAPS))")
        r = subprocess.run([sys.executable, "-c", code], cwd=HERE, env=env, capture_output=True,
                           text=True, encoding="utf-8", timeout=300)
        self.assertEqual(r.returncode, 0, r.stderr[-2000:])
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1]), ["the releases list"])


class DroppedConnectionIsRetried(unittest.TestCase):
    """tools/contributors.py: GitHub closing one connection of the many pages a build reads (as it
    did in this pull request's first run) is asked again, instead of a build without the
    contributors."""

    def test_remote_disconnected(self):
        import http.client
        sys.path.insert(0, str(HERE.parent))
        import contributors
        calls = []

        class Answer:
            headers: dict = {}

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self, *a):
                return b"[]"

        def urlopen(req, timeout=0):
            calls.append(req.full_url)
            if len(calls) < 3:
                raise http.client.RemoteDisconnected("Remote end closed connection without response")
            return Answer()

        with mock.patch.object(contributors.urllib.request, "urlopen", urlopen), \
                mock.patch.object(contributors.time, "sleep", lambda s: None):
            self.assertEqual(contributors._get("https://api.github.com/x")[0], [])
        self.assertEqual(len(calls), 3)

    def test_reply_cut_short(self):
        # A reply GitHub cut off mid-way (IncompleteRead from json.load), seen in #3489's review: the
        # whole contributors list was left out and the release check failed.
        import http.client
        sys.path.insert(0, str(HERE.parent))
        import contributors
        calls = []

        class Answer:
            headers: dict = {}

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self, *a):
                if len(calls) < 3:
                    raise http.client.IncompleteRead(b"[{", 40)
                return b"[]"

        def urlopen(req, timeout=0):
            calls.append(req.full_url)
            return Answer()

        with mock.patch.object(contributors.urllib.request, "urlopen", urlopen), \
                mock.patch.object(contributors.time, "sleep", lambda s: None):
            self.assertEqual(contributors._get("https://api.github.com/x")[0], [])
        self.assertEqual(len(calls), 3)


class RunKeepsRowsAPartialBuildLeftOut(unittest.TestCase):
    """translate_site.py --langs de, with a made-up English build: a row the build didn't show is
    kept when the build couldn't read GitHub, and dropped when it read everything."""

    USED = "Alpha text, shown on the page today."
    LEFT_OUT = "Thanks to"  # on the home page only when the contributors could be read

    def run_tool(self, gaps: list[str]) -> dict:
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            out, log, cats = tmp / "site", tmp / "log", tmp / "cats"
            cats.mkdir()
            left = si.Segment(self.LEFT_OUT, {}, "p")
            (cats / "de.json").write_text(json.dumps({"language": "de", "segments": {
                left.key: {"source": self.LEFT_OUT, "text": "Dank an"}}}), "utf-8")

            def fake_build(cmd, check=False, env=None, **kw):
                out.mkdir(parents=True, exist_ok=True)
                (out / "index.html").write_text(PAGE.format(body=self.USED), "utf-8")
                if env and env.get("MDM_SITE_GAPS"):
                    Path(env["MDM_SITE_GAPS"]).write_text(json.dumps(gaps), "utf-8")
                return subprocess.CompletedProcess(cmd, 0)

            def fake_call(key, model, system, body, spend, **kw):
                return {it["id"]: "Auf Deutsch: " + it["text"] for it in body["items"]}

            with mock.patch.object(ts, "OUT", out), mock.patch.object(ts, "LOG", log), \
                    mock.patch.object(ts, "GAPS_FILE", log / "build-gaps.json", create=True), \
                    mock.patch.object(si, "CATALOGS", cats), mock.patch.object(si, "CHROME", []), \
                    mock.patch.object(si, "js_strings", lambda: []), \
                    mock.patch.object(ts.subprocess, "run", fake_build), \
                    mock.patch.object(ts.tr, "call", fake_call), \
                    mock.patch.object(ts.tr, "api_key", lambda: "not a key"), \
                    mock.patch.object(sys, "argv", ["translate_site.py", "--langs", "de", "--workers", "1"]):
                ts.main()
            return json.loads((cats / "de.json").read_text("utf-8"))["segments"]

    def test_partial_build_drops_nothing(self):
        rows = self.run_tool(["the contributors"])
        sources = sorted(r["source"] for r in rows.values())
        self.assertIn(self.LEFT_OUT, sources, f"the catalog after the run: {sources!r}")
        self.assertIn(self.USED, sources)

    def test_complete_build_drops_unused_rows(self):
        rows = self.run_tool([])
        sources = sorted(r["source"] for r in rows.values())
        self.assertNotIn(self.LEFT_OUT, sources, f"the catalog after the run: {sources!r}")
        self.assertIn(self.USED, sources)


def why(code: str, src: str, text: str) -> str | None:
    return ts.why_not(code, {"seg": si.Segment(src, {}, "p")}, text)


class NamesCheck(unittest.TestCase):
    """why_not()'s names: refusals of #3483's run (ja, ko, pl) that were good translations, and
    the damage the check is there for."""

    def test_good_translations_pass(self):
        cases = [
            # One mention for the English's two (a possessive merged): ja.
            ("ja", "When MDM has none of its own, MDM's own copy of gallery-dl is used.",
             "MDMに独自のものがない場合は、内蔵のgallery-dlが使われます。"),
            # "it" for the second MDM: pl.
            ("pl", "MDM opens the file when MDM has finished the download.",
             "MDM otwiera plik, gdy skończy pobieranie."),
            # Two Windows in the English, one in a ko sentence that joins them.
            ("ko", "Windows 10 and Windows 11 are supported on every kind of PC.",
             "Windows 10과 11을 모든 종류의 PC에서 지원합니다."),
            # 윈도우 is the word "window", not the name.
            ("ko", "MDM opens a small window on Windows.", "MDM은 Windows에서 작은 윈도우를 엽니다."),
            # "Windows" as the word, first in a sentence (#3483's run refused it in 16 languages).
            ("fr", "Windows that stack in a corner", "Fenêtres qui s’empilent dans un coin"),
            # Firefox's own setting is shown in the reader's Firefox language (the 12-20 run).
            ("fr", "Run in Private Windows: choose Allow.", "Exécuter dans les fenêtres privées : choisissez Autoriser."),
            ("de", "<g1>Dialogs:</g1> the window was out of sight. Windows now open centred on the main window.",
             "<g1>Dialoge:</g1> Das Fenster war nicht zu sehen. Fenster öffnen sich jetzt mittig über dem Hauptfenster."),
        ]
        for code, src, text in cases:
            with self.subTest(code=code, src=src):
                self.assertIsNone(why(code, src, text))

    def test_damage_is_refused(self):
        cases = [
            # The name left out entirely.
            ("de", "MDM keeps the list.", "Das Programm behält die Liste.", "MDM"),
            # Translated or spelled in the language's script, beside the kept one.
            ("ja", "MDM runs on Windows.", "MDMはウィンドウズ(Windows)で動作します。", "Windows"),
            ("ru", "MDM runs on Windows.", "MDM (МДМ) работает в Windows.", "MDM"),
            ("ko", "Open it in Firefox.", "Firefox(파이어폭스)에서 여세요.", "Firefox"),
            # Cyrillic letters that look Latin.
            ("ru", "MDM runs on Windows and macOS.", "MDM и МDМ работает в Windows и macOS.", "MDM"),
            # "Windows" the name, first in a sentence too (the review of #3489: a guess from the
            # sentence's shape let these through).
            ("de", "Windows 11 and Linux are supported.", "Linux und Fenster 11 werden unterstützt.", "Windows"),
            ("de", "Windows and Linux are supported.", "Fenster und Linux werden unterstützt.", "Windows"),
            ("de", "Windows asks whether to run the file.", "Das System fragt, ob die Datei laufen soll.", "Windows"),
            ("fr", "Safari opens the file.", "Le navigateur ouvre le fichier.", "Safari"),
            ("de", "Download setup.exe above and run it. Windows may ask whether to allow it.",
             "Laden Sie setup.exe oben herunter und starten Sie sie. Das System fragt vielleicht nach.", "Windows"),
            ("uk", "<g1>Emerald</g1> among the built-in looks", "<g1>Смарагд</g1> серед вбудованих тем", "Emerald"),
            # Names in tags side by side: "<g1>macOS</g1><g2>Windows" is two names.
            ("de", "<g1>macOS</g1><g2>Windows, Mac and Linux</g2>", "<g1>macOS</g1><g2>Fenster, Mac und Linux</g2>",
             "Windows"),
            # macOS only as a transliteration.
            ("ja", "MDM runs on macOS.", "MDMはマックOSで動作します。", "macOS"),
        ]
        for code, src, text, name in cases:
            with self.subTest(code=code, text=text):
                reason = why(code, src, text)
                self.assertIsNotNone(reason, f"{text!r} was kept")
                self.assertIn(f'"{name}"', reason)


class CompleteCheck(unittest.TestCase):
    def test_lists_what_a_language_lacks(self):
        import site_complete_check as complete_check
        a, b = si.Segment("First text of the page.", {}, "p"), si.Segment("Second text.", {}, "p")
        rows = {s.key: {"seg": s} for s in (a, b)}
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(si, "CATALOGS", Path(tmp)):
            for code, segs in (("de", [a, b]), ("fr", [a])):
                (Path(tmp) / f"{code}.json").write_text(json.dumps({"segments": {
                    s.key: {"source": s.text, "text": "x " + s.text} for s in segs}}), "utf-8")
            self.assertEqual(complete_check.missing(rows, ["de", "fr", "ja"]),
                             {"fr": ["Second text."], "ja": ["First text of the page.", "Second text."]})

    def test_fails_when_github_couldnt_be_read(self):
        import site_complete_check as complete_check
        with mock.patch.object(complete_check.ts, "english_rows", lambda build=True: ({}, ["the contributors"])):
            self.assertEqual(complete_check.main([]), 1)
        # No texts at all (no pages where collect() looks): nothing was checked, so it fails.
        with mock.patch.object(complete_check.ts, "english_rows", lambda build=True: ({}, [])):
            self.assertEqual(complete_check.main([]), 1)
        # An empty target/site: collect() still gives the site's own words and the script's texts,
        # but no page text, so it fails too (it passed with 50 texts before).
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(complete_check.ts, "OUT", Path(tmp)), \
                mock.patch.object(complete_check.ts, "english_rows",
                                  lambda build=True: (complete_check.ts.collect(), [])):
            self.assertTrue(complete_check.ts.collect())
            self.assertEqual(complete_check.main([]), 1)
        # One text, in every language's catalog: it passes.
        seg = si.Segment("A text on the page.", {}, "p")
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(si, "CATALOGS", Path(tmp)), \
                mock.patch.object(complete_check.ts, "english_rows",
                                  lambda build=True: ({seg.key: {"seg": seg}}, [])):
            for code, *_ in si.LANGS:
                (Path(tmp) / f"{code}.json").write_text(json.dumps({"segments": {
                    seg.key: {"source": seg.text, "text": "x " + seg.text}}}), "utf-8")
            self.assertEqual(complete_check.main([]), 0)


class WaybillSize(unittest.TestCase):
    """build.py's waybill: the version kept whole, the size's unit translated, its figure kept whole
    and written the page language's way (num(), main.js): one row for every release, "33,6 МБ" in
    Russian. Before, the whole field was translate="no": "33.6 MB" in every language."""

    def test_the_row_holds_the_unit_not_the_figure(self):
        env = {k: v for k, v in os.environ.items()
               if k not in ("MDM_SITE_RELEASED", "GITHUB_TOKEN", "GH_TOKEN", "GITHUB_ACTIONS")}
        env.update(HTTPS_PROXY="http://127.0.0.1:9", HTTP_PROXY="http://127.0.0.1:9",
                   https_proxy="http://127.0.0.1:9", http_proxy="http://127.0.0.1:9")
        code = ("import build\n"
                "build.SETUP_SIZE = '33.6 MB'; build.VERSION = '0.6.1'\n"
                "print(build.waybill_fields())")
        r = subprocess.run([sys.executable, "-c", code], cwd=HERE, env=env, capture_output=True,
                           text=True, encoding="utf-8", timeout=300)
        self.assertEqual(r.returncode, 0, r.stderr[-2000:])
        html = r.stdout.strip().splitlines()[-1]
        self.assertIn('data-num="33.6" data-dec="1"', html)  # main.js writes it the language's way
        texts = [seg.text for seg in si.page_segments(PAGE.format(body=html))]
        self.assertIn("<x1/> <g2><x3/> MB</g2>", texts)
        self.assertFalse([t for t in texts if "33" in t or "0.6.1" in t], texts)


if __name__ == "__main__":
    unittest.main()
