"""tools/i18n/translate.py's checks that depend on a language's script.

    python -m unittest discover -s tools/i18n/tests -v

Needs babel (translate.py imports it); skipped without it.
"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
try:
    import translate
except ImportError:
    translate = None


@unittest.skipIf(translate is None, "babel is not installed")
class ScriptChecks(unittest.TestCase):
    def test_bit_rate_units_stay_latin_in_every_script(self):
        for code in ("ja", "zh-hans", "el", "sr", "lo"):
            for unit in ("Kbit/s", "Mbit/s", "Gbit/s"):
                self.assertIsNone(translate.check(code, "{n} " + unit, "{n} " + unit), (code, unit))

    def test_words_still_need_the_script(self):
        self.assertEqual(translate.check("ja", "Download speed", "Download speed"),
                         "not written in this language's script")

    def test_armenian_colon(self):
        self.assertIsNone(translate.check("hy", "Queue:", "\u0540\u0565\u0580\u0569\u055d"))
        self.assertEqual(translate.check("hy", "Queue:", "\u0540\u0565\u0580\u0569"),
                         "keep the trailing ':'")

    def test_placeholders_still_checked(self):
        self.assertIsNotNone(translate.check("ja", "{n} Mbit/s", "Mbit/s"))

    def test_closing_ellipsis_character_becomes_three_periods(self):
        self.assertEqual(translate.clean("tr", "Dosya\u2026", "File..."), "Dosya...")
        self.assertEqual(translate.clean("tr", "Dosya\u2026", "File"), "Dosya\u2026")
        self.assertEqual(translate.clean("tr", "Dosya", "File..."), "Dosya")


if __name__ == "__main__":
    unittest.main()

