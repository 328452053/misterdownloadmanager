r"""The app's catalogs (i18n/<code>.tsv) as gettext PO files for Weblate, and Weblate's edits back.

    python tools/i18n/po.py export [--langs fr,de]   # i18n/*.tsv -> i18n/po/mdm.pot, i18n/po/<code>.po
    python tools/i18n/po.py check                    # CI: every PO file is what export writes
    python tools/i18n/po.py import [--langs fr,de]   # i18n/po/<code>.po -> i18n/<code>.tsv

The catalogs are the truth: the app, translate.py, reviewed_guard.py and the add-on's locale files
read them. The PO files are their copy for translators on Weblate
(https://hosted.weblate.org/projects/mister-download-manager/), which reads and writes gettext but
not our TSV (its CSV reader takes the comment lines for strings and writes a header, quotes and
CRLF line ends). extract.py and translate.py run `export` after they write; CI runs `check`, so a
pull request that changes a catalog carries its PO files too.

One row, one PO entry, in en.tsv's order: the row's `#.` notes (en.tsv's) are its comments, its
context its msgctxt (`@plural` rows: msgid and msgid_plural, one msgstr per plural form of the
language, in craft-i18n's order), and its state:

    i18n/<code>.tsv                              i18n/po/<code>.po (Weblate)
    `#, machine` (translate.py wrote it)    ->  translated (Weblate: Translated, not approved)
    no flag line (a person checked it)      ->  translated (Weblate: Approved, in its database)
    `#, fuzzy` (a person's, to look at again) -> `#, fuzzy` (Needs editing)
    no row                                  ->  untranslated (empty msgstr)

The project uses Weblate's review workflow: a machine translation shows there as Translated,
waiting for review, and a translation a person checked as Approved; translators look for the
strings not approved yet. Gettext PO has no approved state (only Needs editing, `#, fuzzy`), so
the PO files can't tell a machine row from a checked one: that stays in the catalogs (their
`#, machine` lines) and, on Weblate's side, in its database.

`import` applies only what Weblate changed: each entry whose text or state differs from what
`export` would write is patched into the catalog in place (the row's translation column, its
flag line), a row is added (with en.tsv's notes, where translate.py would put it) or dropped, and
every other byte of the catalog stays as it is. So import then export gives Weblate's file back,
byte for byte, and export then import changes nothing: no loop. A person's edit on Weblate:
  * rewrites a machine row: the new text, a person's row (its `#, machine` line goes);
  * rewrites a reviewed row: the new text, still reviewed (reviewed_guard.py lists it);
  * marks a row Needs editing (a machine row too): `#, fuzzy`, never `#, machine`, so
    translate.py never replaces it (it treats `#, fuzzy` rows as a person's and keeps their flag);
  * clears Needs editing on a `#, fuzzy` row: its `#, fuzzy` line goes, a reviewed row again;
  * empties a translation: the row goes (reviewed_guard.py fails it for a reviewed row, as it
    would in any pull request).
A machine row that comes back translated with its text unchanged stays `#, machine`: the PO file
can't say whether a person approved it on Weblate, so approving without editing isn't carried
back to the catalogs yet (a follow-up issue tracks reading Weblate's approvals).

Each PO file keeps its header as Weblate last wrote it (dates, translator, generator); `export`
writes a header only for a new file, whose Plural-Forms comes from translate.py's plural forms
(babel). Strings are written unwrapped, as Weblate writes them with "Long lines wrapping: No
wrapping" (po_line_wrap -1), so its commits change only the entries people edited.

What this needs from Weblate's component (bilingual "gettext PO file", file mask i18n/po/*.po,
template i18n/po/mdm.pot, push branch `weblate`, .github/workflows/weblate.yml):
  * file format parameter "Long lines wrapping": No wrapping (otherwise `check` fails with
    "other line wrapping", though `import` still reads the texts right);
  * translation flags `placeholders:r"\{[a-z0-9_]+\}", accelerator:&`: Weblate's checks for the
    `{name}` slots craft-i18n fills (a row whose slots differ is skipped, the English shown) and
    the one `&` access key;
  * none of the add-ons that rewrite these files: msgmerge ("Update PO files to match POT"),
    "Remove blank strings", "Cleanup translation files", the POT updaters; and no "Automatic
    translation" (machine text is translate.py's, marked `#, machine`).
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
I18N = ROOT / "i18n"
PO_DIR = I18N / "po"
POT = PO_DIR / "mdm.pot"
PLURALS = ("@plural", "@msgplural")
WEBLATE = "https://hosted.weblate.org/projects/mister-download-manager/"
# Where babel's CLDR is older than craft-i18n's (translate.py's NEWER_CLDR).
PLURAL_FORMS = {"kok": "nplurals=2; plural=(n != 1);"}
ID_NOTE = "#. this language's own name, as its speakers write it (the language menu shows it)"


# ---- The catalogs (craft-i18n's TSV) ------------------------------------------------------------

def tsv_esc(s):
    return s.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n")


def tsv_unesc(s):
    out, i = [], 0
    while i < len(s):
        if s[i] == "\\" and i + 1 < len(s):
            out.append({"n": "\n", "t": "\t", "\\": "\\"}.get(s[i + 1], s[i + 1]))
            i += 2
        else:
            out.append(s[i])
            i += 1
    return "".join(out)


class Catalog:
    """A catalog's lines, kept as they are, and its rows: {(context, source): row}. A row is a dict:
    line (its index), cols (its three columns as written), text (the translation), flag
    ("machine", "fuzzy" or None: the `#, ...` line since the row before, as translate.py and
    reviewed_guard.py read it), flag_line, start (the first of the comment lines right above it)."""

    def __init__(self, text):
        self.lines = text.split("\n")
        self.rows, self.order = {}, []
        flag, flag_line = None, None
        for i, line in enumerate(self.lines):
            if line.startswith("#, machine"):
                flag, flag_line = "machine", i
                continue
            if line.startswith("#, fuzzy") and flag != "machine":
                flag, flag_line = "fuzzy", i
                continue
            if line.startswith("#") or not line.strip():
                continue
            cols = line.split("\t")
            if len(cols) == 3:
                start = i
                while start > 0 and self.lines[start - 1].startswith(("#.", "#,")):
                    start -= 1
                key = (tsv_unesc(cols[0]), tsv_unesc(cols[1]))
                if key not in self.rows:
                    self.rows[key] = {"line": i, "cols": cols, "text": tsv_unesc(cols[2]),
                                      "flag": flag, "flag_line": flag_line, "start": start}
                    self.order.append(key)
            flag, flag_line = None, None

    def text(self):
        return "\n".join(self.lines)


def english():
    """en.tsv's rows in order: [(key, cols, notes)], notes being its `#.` lines as written."""
    out, notes = [], []
    for line in (I18N / "en.tsv").read_text(encoding="utf-8").split("\n"):
        if line.startswith("#."):
            notes.append(line)
            continue
        if line.startswith("#") or not line.strip():
            continue
        cols = line.split("\t")
        if len(cols) == 3:
            out.append(((tsv_unesc(cols[0]), tsv_unesc(cols[1])), cols, notes))
        notes = []
    return out


def languages():
    """(code, english name, native name) of every language with a catalog, en.tsv aside."""
    out = []
    for line in (I18N / "languages.tsv").read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        cols = line.split("\t")
        if cols[0] != "en" and (I18N / f"{cols[0]}.tsv").exists():
            out.append((cols[0], cols[1], cols[2]))
    return out


# ---- gettext PO ----------------------------------------------------------------------------------

PO_ESC = {"\\": "\\\\", '"': '\\"', "\n": "\\n", "\r": "\\r", "\t": "\\t",
          "\a": "\\a", "\b": "\\b", "\f": "\\f", "\v": "\\v"}
PO_UNESC = {v[1]: k for k, v in PO_ESC.items()}


def po_quote(s):
    """One line, as translate-toolkit (Weblate) writes a string with line wrapping off."""
    return '"' + "".join(PO_ESC.get(c, c) for c in s) + '"'


def po_unquote(s):
    s = s.strip()
    if len(s) < 2 or s[0] != '"' or s[-1] != '"':
        raise ValueError(f"not a PO string: {s!r}")
    return re.sub(r"\\(.)", lambda m: PO_UNESC.get(m.group(1), m.group(1)), s[1:-1])


def parse_po(text):
    """(header block as written, entries). An entry: {ctx, id, plural, strs (list, None for
    a missing index), fuzzy, flags}; obsolete (#~) entries are left out."""
    entries, cur, field = [], None, None

    def flush():
        nonlocal cur, field
        if cur is not None and cur.get("id") is not None:
            entries.append(cur)
        cur, field = None, None

    for line in text.split("\n"):
        if not line.strip():
            flush()
            continue
        if line.startswith("#~"):
            continue
        if cur is not None and cur["id"] is not None and not line.startswith('"') and (
                line.startswith("#") or line.startswith(("msgctxt", "msgid "))):
            flush()
        if cur is None:
            cur = {"ctx": None, "id": None, "plural": None, "strs": [], "fuzzy": False, "flags": []}
        if line.startswith("#,"):
            flags = [f.strip() for f in line[2:].split(",") if f.strip()]
            cur["flags"] += flags
            cur["fuzzy"] = cur["fuzzy"] or "fuzzy" in flags
            continue
        if line.startswith("#"):
            continue
        if line.startswith('"'):
            if field is None:
                raise ValueError(f"a string outside an entry: {line!r}")
            kind, n = field
            if kind == "str":
                cur["strs"][n] += po_unquote(line)
            else:
                cur[kind] += po_unquote(line)
            continue
        m = re.match(r"(msgctxt|msgid_plural|msgid|msgstr)(?:\[(\d+)\])?\s+(\".*\")\s*$", line)
        if not m:
            raise ValueError(f"not a PO line: {line!r}")
        word, index, value = m.group(1), m.group(2), po_unquote(m.group(3))
        if word == "msgstr":
            n = int(index or 0)
            while len(cur["strs"]) <= n:
                cur["strs"].append(None)
            cur["strs"][n] = value
            field = ("str", n)
        else:
            kind = {"msgctxt": "ctx", "msgid": "id", "msgid_plural": "plural"}[word]
            cur[kind] = value
            field = (kind, None)
    flush()
    header = None
    if entries and entries[0]["id"] == "" and entries[0]["ctx"] is None:
        entries.pop(0)
        header = text.split("\n\n", 1)[0] + "\n"
    return header, entries


def nplurals(header):
    m = re.search(r"nplurals\s*=\s*(\d+)", header or "")
    return int(m.group(1)) if m else None


def translate_py():
    """tools/i18n/translate.py as a module, by its path (translate-toolkit's package, which
    Weblate's tests load, is named `translate` too)."""
    import importlib.util  # noqa: PLC0415

    here = Path(__file__).resolve().parent
    sys.path.insert(0, str(here))
    spec = importlib.util.spec_from_file_location("mdm_translate", here / "translate.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def plural_forms(code, used=None):
    """The Plural-Forms of a language: craft-i18n's forms (translate.py's plural_forms, the
    categories whole numbers 0..1000 reach, in zero, one, two, few, many, other order) as a
    gettext expression compiled from CLDR's rules by babel. `used`: the number of forms the
    catalog's plural rows have, which craft-i18n checked; it wins where babel's CLDR differs."""
    if code.split("-")[0] in PLURAL_FORMS:
        return PLURAL_FORMS[code.split("-")[0]]
    if used == 1:
        return "nplurals=1; plural=0;"
    try:
        from babel import Locale  # noqa: PLC0415 (as translate.py, a maintainer's tool)
        from babel.plural import _GettextCompiler  # noqa: PLC0415
    except ImportError as e:
        sys.exit(f"a new PO file needs its plural rule from babel ({e}): pip install babel")
    translate = translate_py()
    cats = [c for c, _ in translate.plural_forms(code)]
    if used and used != len(cats):
        sys.exit(f"{code}: the catalog's plural rows have {used} forms, babel's CLDR {len(cats)}: "
                 "add the language's Plural-Forms to PLURAL_FORMS in tools/i18n/po.py")
    if len(cats) == 1:
        return "nplurals=1; plural=0;"
    language = code.split("-")[0]
    tag = "pt" if code == "pt-br" else "pt_PT" if language == "pt" else language
    rule = Locale.parse(tag).plural_form
    compile_ = _GettextCompiler().compile
    # The last form takes what no rule does: "other", or for ru, uk, be and pl (whose "other" is
    # for fractions only) "many".
    last = "other" if "other" in cats else cats[-1]
    parts = [f"({compile_(ast)}) ? {cats.index(cat)} : " for cat, ast in rule.abstract
             if cat in cats and cat != last]
    return f"nplurals={len(cats)}; plural=({''.join(parts)}{cats.index(last)});"


def header_block(lines, comments):
    out = list(comments) + ['msgid ""', 'msgstr ""']
    out += [po_quote(f"{k}: {v}\n") for k, v in lines]
    return "\n".join(out) + "\n"


def entry(key, cols, notes, strs, fuzzy):
    """One PO entry, as written."""
    ctx, source = key
    out = list(notes)
    if ctx == "@id" and not notes:
        out.append(ID_NOTE)
    if fuzzy:
        out.append("#, fuzzy")
    if ctx:
        out.append(f"msgctxt {po_quote(ctx)}")
    if ctx in PLURALS:
        one, other = source.split("|", 1)
        out.append(f"msgid {po_quote(one)}")
        out.append(f"msgid_plural {po_quote(other)}")
        out += [f"msgstr[{i}] {po_quote(s)}" for i, s in enumerate(strs)]
    else:
        out.append(f"msgid {po_quote(source)}")
        out.append(f"msgstr {po_quote(strs[0])}")
    return "\n".join(out) + "\n"


def wanted(key, row, forms):
    """(strs, fuzzy) of a row of a catalog (None: no row) in a language of `forms` plural forms."""
    if row is None:
        return [""] * (forms if key[0] in PLURALS else 1), False
    # Only a person's `#, fuzzy` is Needs editing; a machine row is translated (module docstring).
    fuzzy = row["flag"] == "fuzzy"
    if key[0] not in PLURALS:
        return [row["text"]], fuzzy
    strs = row["text"].split("|")
    if len(strs) != forms:
        raise SystemExit(f"a plural row has {len(strs)} forms where the language has {forms}: "
                         f"{key[1][:60]!r}; fix the row (craft-i18n skips it) and run again")
    return strs, fuzzy


def render_pot(en):
    header = header_block(
        [("Project-Id-Version", "Mister Download Manager"),
         ("Report-Msgid-Bugs-To", "https://github.com/anefzaoui/misterdownloadmanager/issues"),
         ("Language", ""), ("MIME-Version", "1.0"), ("Content-Type", "text/plain; charset=UTF-8"),
         ("Content-Transfer-Encoding", "8bit"), ("Plural-Forms", "nplurals=2; plural=(n != 1);")],
        ["# Mister Download Manager: every English text of the interface, made from i18n/en.tsv",
         "# by tools/i18n/po.py: the template Weblate starts a new language from."])
    body = [entry(key, cols, notes, [""] * (2 if key[0] in PLURALS else 1), False)
            for key, cols, notes in en]
    return "\n".join([header] + body)


def render_po(code, english_name, native, en, catalog, old_header):
    header = old_header
    if header is None:
        used = {len(r["text"].split("|")) for k, r in catalog.rows.items() if k[0] in PLURALS}
        forms = plural_forms(code, used.pop() if len(used) == 1 else None)
        header = header_block(
            [("Project-Id-Version", "Mister Download Manager"),
             ("Report-Msgid-Bugs-To", "https://github.com/anefzaoui/misterdownloadmanager/issues"),
             ("Language", code), ("MIME-Version", "1.0"),
             ("Content-Type", "text/plain; charset=UTF-8"), ("Content-Transfer-Encoding", "8bit"),
             ("Plural-Forms", forms)],
            [f"# Mister Download Manager in {english_name} ({native}), made from i18n/{code}.tsv by",
             f"# tools/i18n/po.py. Translate it on {WEBLATE},",
             f"# or edit i18n/{code}.tsv (see CONTRIBUTING.md)."])
    forms = nplurals(header)
    if not forms:
        raise SystemExit(f"i18n/po/{code}.po: no nplurals in its header")
    body = []
    for key, cols, notes in en:
        strs, fuzzy = wanted(key, catalog.rows.get(key), forms)
        body.append(entry(key, cols, notes, strs, fuzzy))
    return "\n".join([header] + body)


def read(path):
    return path.read_text(encoding="utf-8") if path.exists() else None


def rendered(codes=None, new_files=True):
    """{path: text} of every file export writes (codes: only these languages and the template;
    new_files=False: none for a language that has no PO file yet, whose header needs babel)."""
    en = english()
    out = {POT: render_pot(en)}
    for code, english_name, native in languages():
        if codes and code not in codes:
            continue
        path = PO_DIR / f"{code}.po"
        old = read(path)
        if old is None and not new_files:
            print(f"i18n/po/{code}.po isn't there yet: python tools/i18n/po.py export --langs "
                  f"{code} (with babel installed) writes it")
            continue
        old_header = parse_po(old)[0] if old is not None else None
        catalog = Catalog((I18N / f"{code}.tsv").read_text(encoding="utf-8"))
        out[path] = render_po(code, english_name, native, en, catalog, old_header)
    return out


def export(codes=None, quiet=False, new_files=True):
    PO_DIR.mkdir(exist_ok=True)
    changed = 0
    for path, text in rendered(codes, new_files).items():
        if read(path) != text:
            path.write_text(text, encoding="utf-8", newline="")
            changed += 1
    if not quiet:
        print(f"i18n/po: {changed} file(s) written")
    return changed


def entries_of(text):
    return [(e["ctx"], e["id"], e["plural"], e["strs"], e["fuzzy"]) for e in parse_po(text)[1]]


def check():
    problems = []
    want = rendered(new_files=False)
    problems += [f"i18n/po/{code}.po is missing" for code, _, _ in languages()
                 if PO_DIR / f"{code}.po" not in want]
    for path, text in want.items():
        have = read(path)
        name = path.relative_to(ROOT).as_posix()
        if have is None:
            problems.append(f"{name} is missing")
        elif have != text:
            a, b = entries_of(have), entries_of(text)
            if a == b:
                problems.append(f"{name}: same texts, other line wrapping (Weblate's 'Long lines "
                                "wrapping' must be 'No wrapping')")
            else:
                diff = sum(1 for x, y in zip(a, b) if x != y) + abs(len(a) - len(b))
                problems.append(f"{name}: {diff} entr(y/ies) differ from i18n/{path.stem}.tsv")
    for path in sorted(PO_DIR.glob("*.po")):
        if path not in want:
            problems.append(f"{path.relative_to(ROOT).as_posix()}: no catalog i18n/{path.stem}.tsv")
    for p in problems:
        print(p)
    if problems:
        print("the PO files are made from the catalogs: run python tools/i18n/po.py export (or, "
              "for Weblate's edits, python tools/i18n/po.py import)")
        return 1
    print(f"i18n/po: {len(want)} files match the catalogs")
    return 0


# ---- Weblate's edits into the catalogs ------------------------------------------------------------

def placeholders(s):
    return sorted(re.findall(r"\{([^{}]*)\}", s))


def row_problems(key, text, forms):
    """What craft-i18n would refuse in a row (it skips the row and shows the English)."""
    ctx, source = key
    if any(c != "\t" and (ord(c) < 32 or 0x7f <= ord(c) < 0xa0 or c == "\ufeff") and c != "\n"
           for c in text):
        return "an invisible character"
    if ctx in PLURALS:
        got = text.split("|")
        if len(got) != forms or any(not f for f in got):
            return f"{forms} plural forms expected, all filled in"
        if any(placeholders(f) != placeholders(source.split("|")[1]) for f in got):
            return "placeholders differ from the English"
        return None
    if ctx != "@id":
        if placeholders(text) != placeholders(source):
            return "placeholders differ from the English"
        if text.endswith("…") != source.endswith("…"):
            return "trailing … differs from the English"
    return None


def import_one(en, po_text, catalog):
    """Patch `catalog` with the PO file's edits; returns (new text or None, report lines)."""
    header, entries = parse_po(po_text)
    forms = nplurals(header)
    got = {((e["ctx"] or ""), (e["id"] + "|" + e["plural"]) if e["plural"] is not None else e["id"]):
           e for e in entries}
    lines = catalog.lines
    replace, drop, before, end = {}, set(), {}, []
    order = [k for k, _, _ in en]
    position = {k: i for i, k in enumerate(order)}
    present = sorted((position[k], k) for k in catalog.rows if k in position)
    report = {"checked": [], "rewritten": [], "flagged": [], "added": [], "dropped": [],
              "warnings": []}

    def next_row(key):
        p = position[key]
        for q, k in present:
            if q > p:
                return catalog.rows[k]
        return None

    for key, cols, notes in en:
        e = got.get(key)
        if e is None:
            report["warnings"].append(f"not in the PO file: {key[1][:60]!r}")
            continue
        # Only an explicit empty msgstr clears a translation. A truncated entry or a gap
        # between plural indexes must not erase text or turn a machine row into a reviewed one.
        strs = e["strs"]
        expected = forms if key[0] in PLURALS else 1
        if not expected:
            raise ValueError("no nplurals in the PO header")
        if len(strs) != expected or None in strs:
            raise ValueError(f"expected {expected} msgstr field(s) for {key[1][:60]!r}, "
                             f"got {sum(s is not None for s in strs)}")
        text = "|".join(strs) if key[0] in PLURALS else strs[0]
        translated = any(strs)
        row = catalog.rows.get(key)
        if not translated:
            if row is not None:
                drop.update(range(row["start"], row["line"] + 1))
                report["dropped"].append((key, row["flag"]))
            continue
        flag = "fuzzy" if e["fuzzy"] else None
        if row is None:
            new = [*notes, *(["#, fuzzy"] if flag else []),
                   f"{cols[0]}\t{cols[1]}\t{tsv_esc(text)}"]
            nxt = next_row(key)
            (before.setdefault(nxt["start"], []) if nxt else end).extend(new)
            report["added"].append(key)
        else:
            same = row["text"] == text
            if e["fuzzy"] and same and row["flag"] == "fuzzy":
                continue  # Needs editing, as it was
            if not e["fuzzy"] and same and row["flag"] != "fuzzy":
                continue  # translated, as export writes it: a machine row stays machine
            if row["flag_line"] is not None:
                drop.add(row["flag_line"])
            if flag:
                before.setdefault(row["line"], []).append("#, fuzzy")
            replace[row["line"]] = f"{row['cols'][0]}\t{row['cols'][1]}\t{tsv_esc(text)}"
            if flag:
                report["flagged"].append(key)
            elif row["flag"]:
                report["checked"].append(key)  # a person's now: a machine row edited, or fuzzy cleared
            else:
                report["rewritten"].append(key)
        problem = row_problems(key, text, forms)
        if problem:
            report["warnings"].append(f"{problem}: {key[1][:60]!r}")
    if not (replace or drop or before or end):
        return None, report
    out = []
    for i, line in enumerate(lines):
        if i == len(lines) - 1 and line == "" and end:
            out += end
            end = []
        out += before.get(i, [])
        if i in drop:
            continue
        out.append(replace.get(i, line))
    out += end
    return "\n".join(out), report


def do_import(codes=None):
    en = english()
    changed = 0
    for code, _, _ in languages():
        if codes and code not in codes:
            continue
        po_path, tsv_path = PO_DIR / f"{code}.po", I18N / f"{code}.tsv"
        po_text = read(po_path)
        if po_text is None:
            continue
        catalog = Catalog(tsv_path.read_text(encoding="utf-8"))
        try:
            new, report = import_one(en, po_text, catalog)
        except ValueError as error:
            raise SystemExit(f"i18n/po/{code}.po: {error}") from error
        counts = {k: len(v) for k, v in report.items() if v}
        if counts:
            print(f"{code}: " + ", ".join(f"{v} {k}" for k, v in counts.items()))
        for key in report["rewritten"]:
            print(f"  {code}: reviewed row rewritten by a person: {key[1][:70]!r}")
        for key, flag in report["dropped"]:
            if not flag:
                print(f"  {code}: reviewed row emptied on Weblate: {key[1][:70]!r}")
        for w in report["warnings"]:
            print(f"  {code}: warning: {w}")
        if new is not None:
            tsv_path.write_text(new, encoding="utf-8", newline="")
            changed += 1
    print(f"{changed} catalog(s) changed")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("command", choices=["export", "check", "import"])
    ap.add_argument("--langs", help="comma-separated codes (default: every catalog)")
    args = ap.parse_args()
    codes = set(args.langs.split(",")) if args.langs else None
    if args.command == "export":
        export(codes)
        return 0
    if args.command == "check":
        return check()
    return do_import(codes)


if __name__ == "__main__":
    sys.exit(main())
