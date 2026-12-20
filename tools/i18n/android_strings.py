"""The Android app's own texts (android/app/src/main/res/values/strings.xml) in every language of
i18n/languages.tsv: the start-up error screen (Startup.kt) and the notification channel's name.
They are Android resources, not catalog rows, because the screen must work when the app's engine,
which carries the catalogs, is the thing that failed.

    python tools/i18n/android_strings.py --all              # what each language lacks
    python tools/i18n/android_strings.py --langs de,ja      # a few
    python tools/i18n/android_strings.py --all --dry-run    # what would be sent

Each language's file is values-<qualifier>/strings.xml (folder() says which: Android's names for
Hebrew, Indonesian and the languages with a region, script or variant). Rows a file already has
are never touched; the rows it lacks are translated by tools/i18n/translate.py's models, prompt
and checks (its key, its budget, its review and arbiter passes), with the app's own words for the
same things handed to the model, and added with a `<!-- machine -->` line above each: a native
speaker deletes that line after checking the row. tools/i18n/complete_check.py fails a release
while any language lacks a file or a row (missing()).
"""

import argparse
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RES = ROOT / "android" / "app" / "src" / "main" / "res"

# Android's resource folder for a catalog code, where it isn't values-<code>. Android's Java
# Locale still reports Hebrew and Indonesian by their old codes (iw, in), and resources are looked
# up by those; a region is -r<REGION>; a script needs the b+ form (API 21+). A wrong name is no
# build error: Android shows the English instead. Each was checked with Android's own lookup
# (Resources on API 26 and 36, a phone locale per language); es-US and es-419 phones get es-MX's
# texts. Valencian shares Catalan's file: a variant folder (b+ca+valencia) breaks the Android
# Gradle plugin's resource build ("invalid locale 'ca-'"), and with the region too
# (b+ca+ES+valencia) Android gave every Catalan phone (ca-ES) the Valencian texts.
FOLDERS = {
    "he": "values-iw",
    "id": "values-in",
    "pt-br": "values-pt-rBR",
    "es-mx": "values-es-rMX",
    "fr-ca": "values-fr-rCA",
    "zh-hans": "values-b+zh+Hans",
    "zh-hant": "values-b+zh+Hant",
    "sr-latn": "values-b+sr+Latn",
    "ca-es-valencia": "values-ca",
}
# Languages whose texts are another language's file (above): checked through it, never written.
SHARED = {"ca-es-valencia"}

# What the model is told about each text (it sees "{stage}" where the file has "%1$s").
NOTES = {
    "channel_done": "the name of the app's notification channel in Android's notification settings: "
                    "the notices of downloads that finished or failed. A noun phrase.",
    "startup_failed_title": "the title of the Android app's start-up error screen, shown when the app "
                            "could not start.",
    "startup_failed_body": "the text under that title. The engine is the app's own core program; "
                           "its window is the app's screen.",
    "startup_stage": "{stage} is one of the start-up stages below (e.g. 'loading the app's native "
                     "library'): where the start-up stopped.",
    "startup_timeout": "{n} is a number of seconds (3 to 300), written in Latin digits; {stage} is one "
                       "of the start-up stages below.",
    "startup_library_failed": "{error} is a Java error's class name (e.g. UnsatisfiedLinkError) and "
                              "{message} its message, both left in English.",
    "startup_retry": "a button: start the app again.",
    "startup_copy": "a button: copy the technical details below to the clipboard.",
    "startup_copied": "a short notice shown after the details were copied to the clipboard.",
    "startup_share": "a button: send the start-up log file to another app (Android's share sheet). "
                     "A command.",
    "startup_share_subject": "the subject line of the message the log is shared in.",
    "startup_details_title": "the heading above the technical details (a log).",
}
STAGE_NOTE = ("a start-up stage, shown after 'Stopped at:' and inside '(stopped at: ...)': a short "
              "lowercase phrase (unless the language capitalises it) that reads naturally there.")

# The catalogs' words for the same things (context, English): the screen says them as the app does.
APP_WORDS = {
    "channel_done": [("", "Finished"), ("", "No failed downloads")],
    "startup_copy": [("", "Copy")],
    "startup_copied": [("", "Clipboard")],
    "startup_share": [("", "Share")],
    "startup_stage_unknown": [("", "Unknown")],
}
# A text the app already has, the same words for the same thing: its catalog row is taken as is.
SAME_AS_CATALOG = {"startup_retry": ("", "Try again")}

# The names the model sees for %1$s, %2$s... (else {p1}, {p2}...).
ARGS = {
    "startup_stage": ["stage"],
    "startup_timeout": ["n", "stage"],
    "startup_library_failed": ["error", "message"],
}
FORMAT = re.compile(r"%(\d+)\$[sd]")
MACHINE = "<!-- machine -->"


def folder(code):
    """The res/ folder Android reads `code`'s texts from (e.g. values-pt-rBR)."""
    if code in FOLDERS:
        return FOLDERS[code]
    if len(code) == 3:
        return f"values-b+{code}"
    return f"values-{code}"


def languages(root=ROOT):
    """The catalog codes of i18n/languages.tsv, English left out."""
    out = []
    for line in (root / "i18n" / "languages.tsv").read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        code = line.split("\t")[0]
        if code != "en":
            out.append(code)
    return out


def unescape(text):
    """An Android string resource's text as shown (\\' -> ', \\n -> a line break...)."""
    out, i = [], 0
    text = text or ""
    while i < len(text):
        c = text[i]
        if c == "\\" and i + 1 < len(text):
            out.append({"n": "\n", "t": "\t"}.get(text[i + 1], text[i + 1]))
            i += 2
        else:
            out.append(c)
            i += 1
    return "".join(out)


def escape(text, formatted):
    """`text` as an Android string resource writes it (the XML escapes are ElementTree-free: the
    file is written as text)."""
    # Android breaks Khmer, Lao and Thai lines by its own dictionary: no zero-width spaces.
    s = text.replace("\u200b", "")
    s = s.replace("\\", "\\\\").replace("'", "\\'").replace('"', '\\"').replace("\n", "\\n")
    s = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    if formatted:
        # A % that isn't one of the arguments is a literal one in a formatted string.
        s = re.sub(r"%(?!\d+\$[sd])", "%%", s)
    if s[:1] in ("@", "?"):
        s = "\\" + s
    return s


def read(path):
    """{name: text} for strings, {name: {quantity: text}} for plurals, of a strings.xml; the
    source's untranslatable rows left out."""
    out = {}
    for e in ET.parse(path).getroot():
        if not isinstance(e.tag, str) or e.get("translatable") == "false":
            continue
        if e.tag == "string":
            out[e.get("name")] = unescape("".join(e.itertext()))
        elif e.tag == "plurals":
            out[e.get("name")] = {i.get("quantity"): unescape("".join(i.itertext()))
                                  for i in e if i.tag == "item"}
    return out


def args_of(text):
    texts = text.values() if isinstance(text, dict) else [text]
    return {frozenset(FORMAT.findall(t)) for t in texts}


def missing(root=ROOT):
    """{code: [what it lacks]} for every language of i18n/languages.tsv whose Android file is
    missing, lacks a translatable text of values/strings.xml, lacks a plural's "other" or doesn't
    keep a text's %1$s arguments."""
    res = root / "android" / "app" / "src" / "main" / "res"
    source = read(res / "values" / "strings.xml")
    result = {}
    for code in languages(root):
        path = res / folder(code) / "strings.xml"
        if not path.exists():
            result[code] = [f"{folder(code)}/strings.xml"]
            continue
        have = read(path)
        lacks = []
        for name, text in source.items():
            got = have.get(name)
            if got is None or (isinstance(text, dict) and (not isinstance(got, dict) or "other" not in got)):
                lacks.append(name)
            elif args_of(got) != {frozenset(FORMAT.findall(text["other"] if isinstance(text, dict) else text))}:
                lacks.append(f"{name} (its %1$s arguments)")
        if lacks:
            result[code] = lacks
    return result


def to_model(name, text):
    names = ARGS.get(name, [])

    def sub(m):
        k = int(m.group(1))
        return "{" + (names[k - 1] if k <= len(names) else f"p{k}") + "}"
    return FORMAT.sub(sub, text)


def from_model(name, text):
    names = ARGS.get(name, [])
    for k in range(1, 10):
        text = text.replace("{" + (names[k - 1] if k <= len(names) else f"p{k}") + "}", f"%{k}$s")
    return text


def entry(name, value, quantities=None):
    """The lines of one row: `value` is a text, or a list of forms for `quantities`."""
    if quantities is None:
        return [f'    <string name="{name}">{escape(value, bool(FORMAT.search(value)))}</string>']
    lines = [f'    <plurals name="{name}">']
    for q, form in zip(quantities, value):
        lines.append(f'        <item quantity="{q}">{escape(form, True)}</item>')
    return lines + ["    </plurals>"]


def write(code, english, native, order, rows):
    """Add `rows` ({name: (lines, machine)}) to `code`'s file, in `order`; a file that exists
    keeps every byte it has, the new rows go before its end."""
    path = RES / folder(code) / "strings.xml"
    body = []
    for name in order:
        if name not in rows:
            continue
        lines, machine = rows[name]
        if machine:
            body.append(f"    {MACHINE}")
        body.extend(lines)
    if not body:
        return
    if path.exists():
        text = path.read_text(encoding="utf-8")
        end = text.rindex("</resources>")
        text = text[:end] + "\n".join(body) + "\n" + text[end:]
    else:
        path.parent.mkdir(parents=True, exist_ok=True)
        text = "\n".join([
            '<?xml version="1.0" encoding="utf-8"?>',
            f"<!-- The Android app's own texts in {english} ({native}): values/strings.xml, written by",
            "     tools/i18n/android_strings.py. A row marked machine was translated by a model; a native",
            "     speaker deletes that line after checking it. -->",
            "<resources>", *body, "</resources>", ""])
    path.write_text(text, encoding="utf-8", newline="")


def main():
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import lingo  # noqa: PLC0415
    import translate as tr  # noqa: PLC0415

    ap = argparse.ArgumentParser()
    ap.add_argument("--langs", help="comma-separated codes from i18n/languages.tsv")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--model", default=tr.MODEL)
    ap.add_argument("--review", default=tr.REVIEW_MODEL, help="the model that reviews each draft ('' for none)")
    ap.add_argument("--budget", type=float, default=3.0, help="stop spending at this many dollars")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    langs = [lang for lang in tr.languages() if lang["code"] != "en" and lang["code"] not in SHARED]
    if not args.all:
        want = set((args.langs or "").split(","))
        langs = [lang for lang in langs if lang["code"] in want]
        if not langs:
            sys.exit("pick --langs ar,de,... or --all")

    source_path = RES / "values" / "strings.xml"
    source = read(source_path)
    order = list(source)
    rows = []
    for name, text in source.items():
        notes = ["In MDM's Android app (a phone, not Windows): " + (NOTES.get(name) or STAGE_NOTE)]
        row = {"name": name, "context": "", "notes": notes, "plural": isinstance(text, dict)}
        if row["plural"]:
            row["one"], row["other"] = to_model(name, text["one"]), to_model(name, text["other"])
            row["source"] = row["one"] + "|" + row["other"]
        else:
            row["source"] = to_model(name, text)
        rows.append(row)

    todo, written, state = 0, {}, {}
    for lang in langs:
        code = lang["code"]
        path = RES / folder(code) / "strings.xml"
        have = read(path) if path.exists() else {}
        catalog = tr.read_catalog(code)
        lrows, lacks, ready = list(rows), [], {}
        for i, row in enumerate(rows):
            if row["name"] in have:
                continue
            same = SAME_AS_CATALOG.get(row["name"])
            if same and same in catalog and not tr.check(code, row["source"], catalog[same][0]):
                ready[row["name"]] = (entry(row["name"], from_model(row["name"], catalog[same][0])), catalog[same][1])
                continue
            words = [(src, catalog[(ctx, src)][0]) for ctx, src in APP_WORDS.get(row["name"], [])
                     if (ctx, src) in catalog]
            if words:
                lrows[i] = dict(row, notes=row["notes"] + [
                    "This app already writes " + "; ".join(f'"{e}" as "{t}"' for e, t in words)
                    + ": use the same words for the same things."])
            lacks.append(i)
        todo += len(lacks)
        state[code] = {"lang": lang, "rows": lrows, "lacks": lacks, "ready": ready}
        print(f"{code} ({folder(code)}): {len(have)} there, {len(ready)} from the catalog, {len(lacks)} to translate")
    print(f"{len(langs)} language(s), {todo} text(s) to translate")
    if args.dry_run:
        return

    key = tr.api_key()
    spend = tr.Spend(args.budget)
    failed = {}
    from concurrent.futures import ThreadPoolExecutor  # noqa: PLC0415

    def run(code):
        st = state[code]
        lang, lrows = st["lang"], st["rows"]
        forms = tr.plural_forms(code)
        # Android falls back to "other" and wants it in every plural; where whole numbers never
        # reach it (Russian, Polish...: fractions only), it is asked for too.
        if all(c != "other" for c, _ in forms):
            forms = forms + [("other", "0.5, 1.5, 2.5 (fractions)")]
        done = {}
        if st["lacks"]:
            pairs = lingo.review_pairs(code)
            got, retry = tr.translate_batch(key, args.model, args.review, lang, forms, lrows, st["lacks"],
                                            spend, pairs)
            done.update(got)
            if retry and not spend.over():
                got, retry = tr.translate_batch(key, args.model, args.review, lang, forms, lrows,
                                                list(retry), spend, pairs, retry)
                done.update(got)
            for i, why in retry.items():
                failed.setdefault(code, {})[lrows[i]["name"]] = why
        out = dict(st["ready"])
        for i, t in done.items():
            name = lrows[i]["name"]
            if lrows[i]["plural"]:
                fs = t.split("|") if isinstance(t, str) else t
                if len(forms) == 1:
                    fs = fs[:1]
                out[name] = (entry(name, [from_model(name, f) for f in fs], [c for c, _ in forms]), True)
            else:
                out[name] = (entry(name, from_model(name, t)), True)
        write(code, lang["english"], lang["native"], order, out)
        return code, len(out)

    with ThreadPoolExecutor(max_workers=16) as pool:
        for code, n in pool.map(run, state):
            written[code] = n
    for code, n in sorted(written.items()):
        print(f"{code}: {n} row(s) added" + (f", failed: {failed[code]}" if code in failed else ""))
    print(f"${spend.cost:.4f} over {spend.requests} requests, {spend.tokens_in:,} in / {spend.tokens_out:,} out")
    left = {c: v for c, v in missing().items() if c in state}
    print("missing after:", left or "none")
    return 1 if failed or left else 0


if __name__ == "__main__":
    sys.exit(main())
