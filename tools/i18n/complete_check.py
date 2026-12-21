"""Fail when a catalog lacks rows that i18n/en.tsv has, or a language of the app lacks the
Android app's own texts (a release gate).

    python tools/i18n/complete_check.py [--i18n-dir <dir>]

A row is the pair (context, English text) of a non-comment line. Blank translations and empty
plural forms count as missing, as does a whole catalog absent for a language in languages.tsv.
The release workflow runs this before anything is built: a release must not ship texts that show
in English in another language. Fill in blank reviewed translations by hand, then run
`python tools/i18n/translate.py --all` on main and commit its catalogs (see RELEASING.md).
Pull requests are not gated: they only add English.
Prints the missing rows per language (at most 5 each) and exits 1 when any catalog lacks one.

The Android app's own texts (android/app/src/main/res/values/strings.xml: the start-up error
screen, the notification channel) are checked the same way: every language of
i18n/languages.tsv needs its values-<lang>/strings.xml with every translatable text, each
keeping its %1$s arguments. The fix: `python tools/i18n/android_strings.py --all`.
"""

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import android_strings  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
NOT_CATALOGS = {"en.tsv", "languages.tsv"}


def rows(path, *, translated=False):
    """The (context, source) pairs of a catalog, in file order."""
    out = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        cols = line.split("\t")
        if len(cols) != 3:
            continue
        context, source, text = cols
        if translated:
            forms = text.split("|") if context in ("@plural", "@msgplural") else [text]
            if any(not form.strip() for form in forms):
                continue
        out.append((context, source))
    return out


def missing(i18n):
    """{language code: [(context, source), ...]} of every catalog's missing rows."""
    wanted = rows(i18n / "en.tsv")
    result = {}
    catalogs = {p.stem: p for p in i18n.glob("*.tsv") if p.name not in NOT_CATALOGS}
    registry = i18n / "languages.tsv"
    lines = registry.read_text(encoding="utf-8").splitlines() if registry.is_file() else []
    listed = {line.split("\t", 1)[0] for line in lines if line.strip() and not line.startswith("#")}
    for code in sorted((catalogs.keys() | listed) - {"en"}):
        have = set(rows(catalogs[code], translated=True)) if code in catalogs else set()
        lacks = [r for r in wanted if r not in have]
        if lacks:
            result[code] = lacks
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--i18n-dir", default=str(ROOT / "i18n"))
    ap.add_argument("--root", default=str(ROOT), help="the checkout whose Android texts are checked")
    args = ap.parse_args()
    result = missing(Path(args.i18n_dir))
    for code, lacks in result.items():
        print(f"{code}: {len(lacks)} row(s) missing, e.g.")
        for context, source in lacks[:5]:
            print(f"    {context} | {source[:70]}")
    if result:
        print(f"{len(result)} catalog(s) lack rows of en.tsv: fill in any blank reviewed rows, then run "
              "`python tools/i18n/translate.py --all` on main and commit the catalogs "
              "(RELEASING.md).")
    else:
        print("every catalog has every row of en.tsv")
    android = android_strings.missing(Path(args.root))
    for code, lacks in android.items():
        print(f"{code} (Android, {android_strings.folder(code)}): {len(lacks)} text(s) missing, e.g.")
        for name in lacks[:5]:
            print(f"    {name}")
    if android:
        print(f"{len(android)} language(s) lack Android texts of values/strings.xml: run "
              "`python tools/i18n/android_strings.py --all` and commit its files.")
    else:
        print("every language has every Android text of values/strings.xml")
    return 1 if result or android else 0


if __name__ == "__main__":
    sys.exit(main())
