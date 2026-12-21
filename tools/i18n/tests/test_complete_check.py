"""tools/i18n/complete_check.py: a catalog missing a row of en.tsv fails; a full one passes. The
same for the Android app's own texts (tools/i18n/android_strings.py): a language without its
values-<lang>/strings.xml, or lacking a text or an argument of it, fails.

    python -I -m unittest discover -s tools/i18n/tests -v
"""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import android_strings  # noqa: E402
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

    def test_a_listed_language_without_a_catalog_lacks_every_row(self):
        root = self.folder(EN)
        (root / "languages.tsv").write_text("# code\tenglish\tnative\nen\tEnglish\tEnglish\n"
                                            "de\tGerman\tDeutsch\nfr\tFrench\tFrançais\n", encoding="utf-8")
        expected = [("@id", "language.name"), ("menu", "Open"), ("menu", "Close")]
        self.assertEqual(complete_check.missing(root), {"fr": expected})

    def test_blank_translations_and_empty_plural_forms_are_missing(self):
        plural = "@plural\tFile|Files\t"
        root = self.folder("@id\tlanguage.name\tDeutsch\nmenu\tOpen\t\nmenu\tClose\t  \n"
                           + plural + "Datei|\n")
        (root / "en.tsv").write_text(EN + plural + "File|Files\n", encoding="utf-8")
        expected = [("menu", "Open"), ("menu", "Close"), ("@plural", "File|Files")]
        self.assertEqual(complete_check.missing(root), {"de": expected})

    def test_real_catalogs_run(self):
        self.assertIsInstance(complete_check.missing(complete_check.ROOT / "i18n"), dict)

    def test_standalone_catalogs_without_a_language_list_still_check_their_rows(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "en.tsv").write_text(EN, encoding="utf-8")
            (root / "de.tsv").write_text("@id\tlanguage.name\tDeutsch\nmenu\tOpen\tÖffnen\n", encoding="utf-8")
            self.assertEqual(complete_check.missing(root), {"de": [("menu", "Close")]})


SOURCE = """<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="app_name" translatable="false">Mister Download Manager</string>
    <string name="title">MDM couldn\\'t start</string>
    <string name="stage">Stopped at: %1$s</string>
    <plurals name="wait">
        <item quantity="one">%1$s second</item>
        <item quantity="other">%1$s seconds</item>
    </plurals>
</resources>
"""

GERMAN = """<?xml version="1.0" encoding="utf-8"?>
<resources>
    <!-- machine -->
    <string name="title">MDM konnte nicht starten</string>
    <string name="stage">Angehalten bei: %1$s</string>
    <plurals name="wait">
        <item quantity="one">%1$s Sekunde</item>
        <item quantity="other">%1$s Sekunden</item>
    </plurals>
</resources>
"""


class AndroidTexts(unittest.TestCase):
    def root(self, files):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "i18n").mkdir()
        (root / "i18n" / "languages.tsv").write_text(
            "# code\tenglish\nen\tEnglish\nde\tGerman\nhe\tHebrew\npt-br\tPortuguese (Brazil)\n",
            encoding="utf-8")
        res = root / "android" / "app" / "src" / "main" / "res"
        for name, text in {"values": SOURCE, **files}.items():
            (res / name).mkdir(parents=True)
            (res / name / "strings.xml").write_text(text, encoding="utf-8")
        return root

    def test_missing_file_text_and_argument_are_found(self):
        hebrew = GERMAN.replace('    <string name="title">MDM konnte nicht starten</string>\n', "")
        brazil = GERMAN.replace("Angehalten bei: %1$s", "Parou em")
        root = self.root({"values-de": GERMAN, "values-iw": hebrew, "values-pt-rBR": brazil})
        self.assertEqual(android_strings.missing(root),
                         {"he": ["title"], "pt-br": ["stage (its %1$s arguments)"]})
        (root / "android/app/src/main/res/values-pt-rBR/strings.xml").unlink()
        self.assertEqual(android_strings.missing(root)["pt-br"], ["values-pt-rBR/strings.xml"])

    def test_a_plural_needs_its_other_form(self):
        root = self.root({"values-de": GERMAN, "values-iw": GERMAN,
                          "values-pt-rBR": GERMAN.replace('quantity="other"', 'quantity="many"')})
        self.assertEqual(android_strings.missing(root), {"pt-br": ["wait"]})

    def test_complete_files_pass(self):
        root = self.root({"values-de": GERMAN, "values-iw": GERMAN, "values-pt-rBR": GERMAN})
        self.assertEqual(android_strings.missing(root), {})

    def test_android_folder_names(self):
        want = {"de": "values-de", "he": "values-iw", "id": "values-in", "pt-br": "values-pt-rBR",
                "es-mx": "values-es-rMX", "fr-ca": "values-fr-rCA", "zh-hans": "values-b+zh+Hans",
                "zh-hant": "values-b+zh+Hant", "sr": "values-sr", "sr-latn": "values-b+sr+Latn",
                "ca-es-valencia": "values-ca", "fil": "values-b+fil", "chr": "values-b+chr"}
        self.assertEqual({c: android_strings.folder(c) for c in want}, want)

    def test_escapes_read_back_as_written(self):
        import xml.etree.ElementTree as ET
        for text, formatted in [("l'app \"x\" & <b>", False), ("@home", False), ("?x", False),
                                ("50% de %1$s", True), ("a\\b\nc", False)]:
            xml = f"<string>{android_strings.escape(text, formatted)}</string>"
            got = android_strings.unescape(ET.fromstring(xml).text)
            self.assertEqual(got.replace("%%", "%"), text, xml)
        # Android breaks Khmer lines itself: the zero-width spaces of the catalogs are left out.
        self.assertEqual(android_strings.escape("\u1780\u200b\u1781", False), "\u1780\u1781")

    def test_real_android_texts_are_complete(self):
        # Every language the app offers has the Android app's own texts (complete_check.py gates releases on it).
        self.assertEqual(android_strings.missing(), {})


if __name__ == "__main__":
    unittest.main()
