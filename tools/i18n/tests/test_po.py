"""tools/i18n/po.py: the catalogs as Weblate's PO files and back, on the real catalogs.

    python -I -m unittest discover -s tools/i18n/tests -v

Standard library only. Two classes need what Weblate itself runs and skip without it:
WeblateWrites (translate-toolkit, the library Weblate reads and writes PO files with) and
PluralForms (babel, as translate.py).
"""

import gettext
import sys
import unittest
from pathlib import Path

try:  # translate-toolkit's package is `translate`, as tools/i18n/translate.py: import it first
    from translate.storage import pypo
except ImportError:
    pypo = None

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import po  # noqa: E402

EN = po.english()
LANGS = {code: (english, native) for code, english, native in po.languages()}


def catalog_text(code):
    return (po.I18N / f"{code}.tsv").read_text(encoding="utf-8")


def header_of(code):
    text = po.read(po.PO_DIR / f"{code}.po")
    return po.parse_po(text)[0] if text else None


def render(code, text, header):
    english, native = LANGS[code]
    return po.render_po(code, english, native, EN, po.Catalog(text), header)


def blocks(po_text):
    return po_text.split("\n\n")


def edit(po_text, msgid, change):
    """The PO text with the entry of `msgid` (its msgid line) changed by `change(block)`."""
    want = f"msgid {po.po_quote(msgid)}"
    parts = blocks(po_text)
    hits = [i for i, b in enumerate(parts) if want in b.split("\n")]
    assert len(hits) == 1, (msgid, len(hits))
    parts[hits[0]] = change(parts[hits[0]])
    return "\n\n".join(parts)


def set_msgstr(block, text):
    return "\n".join(f"msgstr {po.po_quote(text)}" if line.startswith("msgstr ") else line
                     for line in block.split("\n"))


def unfuzzy(block):
    return "\n".join(line for line in block.split("\n") if line != "#, fuzzy")


def fuzzy(block):
    lines = block.split("\n")
    at = next(i for i, line in enumerate(lines) if line.startswith(("msgctxt", "msgid")))
    return "\n".join(lines[:at] + ["#, fuzzy"] + lines[at:])


def pick(code, flag):
    """The first row without a context or placeholders whose flag is `flag` (None: reviewed)."""
    cat = po.Catalog(catalog_text(code))
    for key, _, _ in EN:
        row = cat.rows.get(key)
        if row and row["flag"] == flag and key[0] == "" and "{" not in key[1]:
            return key, row
    raise AssertionError(f"{code}: no row flagged {flag}")


def with_fuzzy(code, row):
    """The catalog's text with a `#, fuzzy` line above `row` (a person's, marked Needs editing)."""
    lines = catalog_text(code).split("\n")
    lines.insert(row["line"], "#, fuzzy")
    return "\n".join(lines)


def missing(code):
    """A row without a context or placeholders that the catalog lacks, and the catalog text: the
    first untranslated one, or, when every row is translated, the first one taken out (with the
    comment and flag lines above it) so the test can add it back."""
    text = catalog_text(code)
    cat = po.Catalog(text)
    for key, _, _ in EN:
        if key not in cat.rows and key[0] == "" and "{" not in key[1]:
            return key, text
    for key, _, _ in EN:
        row = cat.rows.get(key)
        if row and key[0] == "" and "{" not in key[1]:
            lines = text.split("\n")
            assert row["flag_line"] is None or row["flag_line"] >= row["start"], key
            return key, "\n".join(lines[:row["start"]] + lines[row["line"] + 1:])
    raise AssertionError(f"{code}: no row to add")


def diff(a, b):
    """(removed lines, added lines) between two texts, as line sets with their positions."""
    import difflib
    removed, added = [], []
    for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, a.split("\n"), b.split("\n"),
                                                       autojunk=False).get_opcodes():
        if tag in ("replace", "delete"):
            removed += a.split("\n")[i1:i2]
        if tag in ("replace", "insert"):
            added += b.split("\n")[j1:j2]
    return removed, added


class RoundTrip(unittest.TestCase):
    def test_every_catalog_survives_tsv_po_tsv_byte_for_byte(self):
        self.assertGreater(len(LANGS), 80)
        for code in LANGS:
            with self.subTest(code=code):
                text = catalog_text(code)
                po_text = render(code, text, header_of(code))
                new, report = po.import_one(EN, po_text, po.Catalog(text))
                self.assertIsNone(new, report)
                self.assertFalse(any(report.values()), report)

    def test_the_po_parser_reads_what_export_writes(self):
        for code in ("ar", "ja", "de", "ru", "zh-hans"):
            with self.subTest(code=code):
                cat = po.Catalog(catalog_text(code))
                header, entries = po.parse_po(render(code, catalog_text(code), header_of(code)))
                self.assertEqual(len(entries), len(EN))
                for (key, _, _), e in zip(EN, entries):
                    self.assertEqual(e["ctx"] or "", key[0])
                    row = cat.rows.get(key)
                    if row and key[0] not in po.PLURALS:
                        self.assertEqual(e["strs"], [row["text"]])
                        self.assertEqual(e["fuzzy"], row["flag"] == "fuzzy")

    def test_the_template_has_every_english_row(self):
        header, entries = po.parse_po(po.render_pot(EN))
        self.assertIn("Plural-Forms", header)
        self.assertEqual(len(entries), len(EN))
        self.assertTrue(all(not any(e["strs"]) and not e["fuzzy"] for e in entries))


class WeblateEdits(unittest.TestCase):
    """What a person does on Weblate, written as Weblate writes it, then imported."""

    def apply(self, code, po_text, text=None):
        text = catalog_text(code) if text is None else text
        new, report = po.import_one(EN, po_text, po.Catalog(text))
        self.assertIsNotNone(new)
        # Loop-free: the catalog it gives makes the same PO file again.
        self.assertEqual(render(code, new, po.parse_po(po_text)[0]), po_text)
        return text, new, report

    def base(self, code, text=None):
        return render(code, catalog_text(code) if text is None else text, header_of(code))

    def test_a_machine_row_is_exported_translated_and_a_persons_fuzzy_row_fuzzy(self):
        code = "fr"
        mkey, mrow = pick(code, "machine")
        rkey, rrow = pick(code, None)
        text = with_fuzzy(code, rrow)
        entries = {e["id"]: e for e in po.parse_po(self.base(code, text))[1] if not e["ctx"]}
        self.assertEqual(entries[mkey[1]]["strs"], [mrow["text"]])
        self.assertFalse(entries[mkey[1]]["fuzzy"], "a machine row is Translated on Weblate")
        self.assertEqual(entries[rkey[1]]["strs"], [rrow["text"]])
        self.assertTrue(entries[rkey[1]]["fuzzy"], "a person's #, fuzzy row stays Needs editing")

    def test_an_unchanged_machine_row_stays_machine(self):
        # What Weblate sends back for a machine row nobody edited (approved there or not) is the
        # translated entry export wrote: nothing to import, the `#, machine` line stays.
        for code in ("fr", "ar", "ja"):
            with self.subTest(code=code):
                key, row = pick(code, "machine")
                text = catalog_text(code)
                new, report = po.import_one(EN, self.base(code), po.Catalog(text))
                self.assertIsNone(new, report)
                self.assertEqual(po.Catalog(text).rows[key]["flag"], "machine")

    def test_a_person_rewriting_a_machine_row_makes_it_theirs(self):
        for code in ("fr", "ar", "ja"):
            with self.subTest(code=code):
                key, row = pick(code, "machine")
                better = row["text"] + " (2)"
                text, new, report = self.apply(
                    code, edit(self.base(code), key[1], lambda b: set_msgstr(b, better)))
                line = text.split("\n")[row["line"]]
                self.assertEqual(diff(text, new), (["#, machine", line],
                                                   [line.rsplit("\t", 1)[0] + "\t" + better]))
                self.assertEqual(report["checked"], [key])
                self.assertIsNone(po.Catalog(new).rows[key]["flag"])

    def test_needs_editing_on_an_unchanged_machine_row_is_a_fuzzy_line(self):
        code = "de"
        key, row = pick(code, "machine")
        text, new, report = self.apply(code, edit(self.base(code), key[1], fuzzy))
        self.assertEqual(diff(text, new), (["#, machine"], ["#, fuzzy"]))
        self.assertEqual(po.Catalog(new).rows[key]["flag"], "fuzzy")
        self.assertEqual(po.Catalog(new).rows[key]["text"], row["text"])
        self.assertEqual(report["flagged"], [key])

    def test_a_persons_fuzzy_row_left_needs_editing_stays_fuzzy(self):
        code = "it"
        key, row = pick(code, None)
        text = with_fuzzy(code, row)
        new, report = po.import_one(EN, self.base(code, text), po.Catalog(text))
        self.assertIsNone(new, report)
        self.assertEqual(po.Catalog(text).rows[key]["flag"], "fuzzy")

    def test_clearing_needs_editing_on_a_persons_row_removes_its_fuzzy_line(self):
        code = "it"
        key, row = pick(code, None)
        text = with_fuzzy(code, row)
        _, new, report = self.apply(code, edit(self.base(code, text), key[1], unfuzzy), text)
        self.assertEqual(new, catalog_text(code))
        self.assertEqual(report["checked"], [key])

    def test_a_person_rewriting_a_reviewed_row_changes_only_its_translation(self):
        code = "it"
        key, row = pick(code, None)
        better = row["text"] + " (2)"
        text, new, report = self.apply(
            code, edit(self.base(code), key[1], lambda b: set_msgstr(b, better)))
        line = text.split("\n")[row["line"]]
        self.assertEqual(diff(text, new), ([line], [line.rsplit("\t", 1)[0] + "\t" + better]))
        self.assertEqual(report["rewritten"], [key])

    def test_needs_editing_on_a_reviewed_row_is_a_fuzzy_line_never_machine(self):
        code = "ar"
        key, row = pick(code, None)
        text, new, report = self.apply(code, edit(self.base(code), key[1], fuzzy))
        self.assertEqual(diff(text, new), ([], ["#, fuzzy"]))
        lines = new.split("\n")
        self.assertEqual(lines[lines.index("#, fuzzy") + 1], text.split("\n")[row["line"]])
        self.assertEqual(report["flagged"], [key])

    def test_a_machine_row_edited_and_marked_needs_editing_becomes_a_persons_fuzzy_row(self):
        code = "de"
        key, row = pick(code, "machine")
        text, new, _ = self.apply(
            code, edit(self.base(code), key[1], lambda b: fuzzy(set_msgstr(b, "Neu"))))
        removed, added = diff(text, new)
        self.assertEqual(sorted(removed), sorted(["#, machine", text.split("\n")[row["line"]]]))
        self.assertEqual(added[0], "#, fuzzy")
        self.assertTrue(added[1].endswith("\tNeu"))

    def test_a_new_translation_is_added_with_its_notes_where_translate_py_puts_it(self):
        code = "ja"
        key, start = missing(code)
        text, new, report = self.apply(
            code, edit(self.base(code, start), key[1], lambda b: set_msgstr(b, "新しい")), start)
        removed, added = diff(text, new)
        self.assertEqual(removed, [])
        notes = next(n for k, _, n in EN if k == key)
        self.assertEqual(added, [*notes, f"{po.tsv_esc(key[0])}\t{po.tsv_esc(key[1])}\t新しい"])
        self.assertEqual(report["added"], [key])
        # In en.tsv's order: the row before it in the catalog comes before it in en.tsv too.
        order = [k for k, _, _ in EN]
        keys = po.Catalog(new).order
        at = keys.index(key)
        if at:
            self.assertLess(order.index(keys[at - 1]), order.index(key))

    def test_a_plural_in_six_forms(self):
        code = "ar"
        cat = po.Catalog(catalog_text(code))
        key = next(k for k, _, _ in EN if k[0] == "@plural" and cat.rows.get(k)
                   and cat.rows[k]["flag"] == "machine")
        one = key[1].split("|")[0]
        forms = [f"{{n}} صيغة {i}" for i in range(6)]

        def six(block):
            out = [line for line in block.split("\n") if not line.startswith("msgstr[")]
            out += [f"msgstr[{i}] {po.po_quote(f)}" for i, f in enumerate(forms)]
            return unfuzzy("\n".join(out))

        text, new, _ = self.apply(code, edit(self.base(code), one, six))
        removed, added = diff(text, new)
        self.assertIn("#, machine", removed)
        self.assertEqual(added[-1].split("\t")[2], "|".join(forms))

    def test_a_missing_msgstr_is_not_an_instruction_to_empty_a_row(self):
        code = "fr"
        key, _ = pick(code, "machine")
        text = self.base(code)
        marker = f"msgid {po.po_quote(key[1])}\n"
        truncated = text[:text.index(marker) + len(marker)]
        for tail in ("", 'msgid "Next"\nmsgstr "Suivant"\n'):
            with self.subTest(tail=tail), self.assertRaisesRegex(ValueError, "msgstr"):
                po.import_one(EN, truncated + tail, po.Catalog(catalog_text(code)))

    def test_a_missing_plural_form_stops_the_import_even_between_other_forms(self):
        code = "ar"
        text = self.base(code)
        for index in (2, 5):
            with self.subTest(index=index):
                line = next(s for s in text.splitlines() if s.startswith(f"msgstr[{index}] "))
                incomplete = text.replace(line + "\n", "", 1)
                with self.assertRaisesRegex(ValueError, "msgstr"):
                    po.import_one(EN, incomplete, po.Catalog(catalog_text(code)))

    def test_emptying_a_machine_row_drops_it_with_its_notes(self):
        code = "fr"
        key, row = pick(code, "machine")
        text, new, report = self.apply(
            code, edit(self.base(code), key[1], lambda b: unfuzzy(set_msgstr(b, ""))))
        removed, added = diff(text, new)
        self.assertEqual(added, [])
        self.assertEqual(removed, text.split("\n")[row["start"]:row["line"] + 1])
        self.assertEqual(report["dropped"], [(key, "machine")])

    def test_the_header_weblate_rewrites_is_kept(self):
        code = "fr"
        po_text = self.base(code).replace(
            '"Language: fr\\n"\n', '"Language: fr\\n"\n"PO-Revision-Date: 2026-12-08 10:00+0000\\n"\n'
            '"Last-Translator: Someone <someone@example.org>\\n"\n"X-Generator: Weblate 5.15\\n"\n', 1)
        self.assertEqual(render(code, catalog_text(code), po.parse_po(po_text)[0]), po_text)


class Check(unittest.TestCase):
    def test_the_committed_po_files_match_the_catalogs(self):
        self.assertEqual(po.check(), 0)


@unittest.skipIf(pypo is None, "translate-toolkit (what Weblate uses) isn't installed")
class WeblateWrites(unittest.TestCase):
    """translate-toolkit reading and writing our files as Weblate does (po_line_wrap -1)."""

    def _parse(self, text):
        s = pypo.pofile(width=-1)
        s.parse(text.encode("utf-8"))
        return s

    def test_an_unchanged_file_is_written_back_byte_for_byte(self):
        for path in [po.POT, *sorted(po.PO_DIR.glob("*.po"))]:
            with self.subTest(file=path.name):
                text = path.read_text(encoding="utf-8")
                self.assertEqual(bytes(self._parse(text)).decode("utf-8"), text)

    def test_weblate_edits_come_back_as_exactly_those_rows(self):
        for code in ("ar", "ja", "fr", "de", "ru", "zh-hans", "he"):
            with self.subTest(code=code):
                text = catalog_text(code)
                store = self._parse(render(code, text, header_of(code)))
                cat = po.Catalog(text)
                plain = [u for u in store.units if not u.isheader() and u.getcontext() == ""
                         and "{" not in u.source and not u.source.endswith("…")]
                flag = {u: cat.rows[("", u.source)]["flag"] for u in plain
                        if ("", u.source) in cat.rows}
                # Machine rows are Translated on Weblate, like a person's: only the catalog
                # tells them apart.
                self.assertTrue(all(u.istranslated() for u in flag))
                machine = [u for u in flag if flag[u] == "machine"][:3]
                reviewed = [u for u in flag if flag[u] is None][:2]
                machine[0].markfuzzy(True)                       # Needs editing
                machine[1].target = "x " + machine[1].target     # a person's fix
                # machine[2] left as it is (approved on Weblate or not): stays machine
                want = {"checked": 1, "flagged": 1}
                empty = [u for u in plain if not u.target][:1]
                if empty:  # most catalogs are complete now
                    empty[0].target = "y"                        # translated
                    want["added"] = 1
                if len(reviewed) == 2:  # ja and he have none yet but their own name
                    reviewed[0].target = reviewed[0].target + " !"   # a person's fix
                    reviewed[1].markfuzzy(True)                      # Needs editing
                    want.update(rewritten=1, flagged=2)
                store.updateheader(add=True, x_generator="Weblate 5.15",
                                   last_translator="Someone <someone@example.org>")
                written = bytes(store).decode("utf-8")
                new, report = po.import_one(EN, written, cat)
                self.assertEqual({k: len(v) for k, v in report.items() if v}, want)
                self.assertEqual(render(code, new, po.parse_po(written)[0]), written)
                after = po.Catalog(new)
                self.assertEqual(sum(1 for r in after.rows.values() if r["flag"] == "machine"),
                                 sum(1 for r in cat.rows.values() if r["flag"] == "machine") - 2)
                self.assertEqual(after.rows[("", machine[0].source)]["flag"], "fuzzy")
                self.assertIsNone(after.rows[("", machine[1].source)]["flag"])
                self.assertEqual(after.rows[("", machine[2].source)]["flag"], "machine")


try:
    import babel  # noqa: F401
except ImportError:
    babel = None


@unittest.skipIf(babel is None, "babel (translate.py imports it) isn't installed")
class TranslatePy(unittest.TestCase):
    def test_rewriting_a_catalog_keeps_a_persons_fuzzy_row_and_its_flag(self):
        import shutil
        import tempfile
        translate = po.translate_py()
        code = "ar"
        key, row = pick(code, None)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            shutil.copy(po.I18N / "en.tsv", tmp / "en.tsv")
            lines = catalog_text(code).split("\n")
            lines.insert(row["line"], "#, fuzzy")
            (tmp / f"{code}.tsv").write_text("\n".join(lines), encoding="utf-8", newline="")
            translate.I18N = tmp
            rows = [{"context": c, "source": s, "notes": n, "plural": c == "@plural"}
                    for c, s, n in translate.source_rows()]
            have = translate.read_catalog(code)
            done, machine = {}, {}
            for i, r in enumerate(rows):
                old = have.get((r["context"], r["source"]))
                if old and not (r["context"] == "@id"):
                    done[i], machine[i] = old
            self.assertFalse(have[key][1], "a #, fuzzy row is a person's, not machine")
            lang = {"code": code, "english": "Arabic", "native": "العربية"}
            translate.write_catalog(lang, rows, done, machine)
            after = po.Catalog((tmp / f"{code}.tsv").read_text(encoding="utf-8"))
            self.assertEqual(after.rows[key]["flag"], "fuzzy")
            self.assertEqual(after.rows[key]["text"], row["text"])


@unittest.skipIf(babel is None, "babel (translate.py's plural rules) isn't installed")
class PluralForms(unittest.TestCase):
    def test_each_files_rule_picks_the_form_craft_i18n_uses_for_0_to_1000(self):
        from babel import Locale
        translate = po.translate_py()
        for code in LANGS:
            with self.subTest(code=code):
                header = header_of(code)
                rule = header.split("plural=", 1)[1].split(";")[0]
                n = po.nplurals(header)
                cat = po.Catalog(catalog_text(code))
                forms = {len(r["text"].split("|")) for k, r in cat.rows.items() if k[0] == "@plural"}
                self.assertEqual(forms, {n})
                if n == 1 or code.split("-")[0] in po.PLURAL_FORMS:
                    continue
                pick_form = gettext.c2py(rule)
                cats = [c for c, _ in translate.plural_forms(code)]
                language = code.split("-")[0]
                tag = "pt" if code == "pt-br" else "pt_PT" if language == "pt" else language
                cldr = Locale.parse(tag).plural_form
                last = "other" if "other" in cats else cats[-1]
                for k in range(1001):
                    want = cldr(k) if cldr(k) in cats else last
                    self.assertEqual(pick_form(k), cats.index(want), (code, k))


if __name__ == "__main__":
    unittest.main()
