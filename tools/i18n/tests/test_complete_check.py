"""tools/i18n/complete_check.py: a catalog missing a row of en.tsv fails; a full one passes.

    python -I -m unittest discover -s tools/i18n/tests -v
"""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import complete_check  # noqa: E402

EN = "@id\tlanguage.name\tEnglish\nmenu\tOpen\tOpen\nmenu\tClose\tClose\n"


class CompleteCheck(unittest.TestCase):
    def folder(self, de):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "en.tsv").write_text(EN, encoding="utf-8")
        (root / "languages.tsv").write_text("de\tGerman\tDeutsch\n", encoding="utf-8")
        (root / "de.tsv").write_text(de, encoding="utf-8")
        return root

    def test_missing_row_is_found(self):
        root = self.folder("@id\tlanguage.name\tDeutsch\nmenu\tOpen\t\u00d6ffnen\n")
        self.assertEqual(complete_check.missing(root), {"de": [("menu", "Close")]})

    def test_full_catalog_passes(self):
        root = self.folder("@id\tlanguage.name\tDeutsch\nmenu\tOpen\t\u00d6ffnen\n"
                           "#, machine\nmenu\tClose\tSchlie\u00dfen\n")
        self.assertEqual(complete_check.missing(root), {})

    def test_real_catalogs_run(self):
        self.assertIsInstance(complete_check.missing(complete_check.ROOT / "i18n"), dict)


if __name__ == "__main__":
    unittest.main()
