"""Run the benchmark reporter on recorded outcomes without launching either client.

    python -I -m unittest discover -s tools/bench/tests -v
"""

import json
import subprocess
import sys
import tempfile
import unittest
from importlib.util import find_spec
from pathlib import Path

REPORT = Path(__file__).resolve().parents[1] / "report.py"


@unittest.skipUnless(sys.platform == "win32" and find_spec("scipy"), "the Windows benchmark needs SciPy")
class ReportTest(unittest.TestCase):
    def test_failed_runs_agree_in_the_plot_summary_and_report(self):
        # bench.py polls for the expected size, then checks the file again after the client settles.
        def run(i, ok, size):
            return dict(scenario="small-256k", client="MDM", run=i, warmup=i < 0, name=f"{i}.bin",
                        ok=ok, e2e_ms=10 + i if ok else None, expected_bytes=262144, file_bytes=size,
                        cpu_ms=3, peak_ws_mb=5)

        runs = [run(-1, False, None), run(0, True, 262144), run(1, True, 262143), run(2, False, 262144)]
        env = dict.fromkeys(("date", "cpu", "ram_gb", "os", "server", "settings", "idm_version", "mdm_commit"), "test")
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            (path / "environment.json").write_text(json.dumps(env))
            (path / "runs.json").write_text(json.dumps(runs))
            (path / "server.jsonl").touch()
            subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPORT), tmp], check=True, stdout=subprocess.DEVNULL)
            data = json.loads((path / "results.json").read_text())
            report = (path / "REPORT.md").read_text(encoding="utf-8")
        summary = data["scenarios"][0]["clients"]["MDM"]
        self.assertEqual((summary["runs"], summary["failed"]), (3, 2))
        self.assertEqual(summary["e2e_ms"], [10])
        plotted = [r["e2e_ms"] for r in data["runs"] if not r["warmup"] and r["ok"]]
        self.assertEqual(plotted, summary["e2e_ms"])
        self.assertIn("small-256k MDM (2/3 failed)", report)
