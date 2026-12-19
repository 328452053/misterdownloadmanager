"""Fail when a catalog lacks rows that i18n/en.tsv has (a release gate).

    python tools/i18n/complete_check.py [--i18n-dir <dir>]

A row is the pair (context, English text) of a non-comment line; `@plural` rows count too.
The release workflow runs this before anything is built: a release must not ship texts that show
in English in another language. The fix is `python tools/i18n/translate.py --all` on main (see
RELEASING.md), then commit its catalogs. Pull requests are not gated: they only add English.
Prints the missing rows per language (at most 5 each) and exits 1 when any catalog lacks one.
"""

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOT_CATALOGS = {"en.tsv", "languages.tsv"}


def rows(path):
    """The (context, source) pairs of a catalog, in file order."""
    out = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        cols = line.split("\t")
        if len(cols) == 3:
            out.append((cols[0], cols[1]))
    return out


def missing(i18n):
    """{language code: [(context, source), ...]} of every catalog's missing rows."""
    wanted = rows(i18n / "en.tsv")
    result = {}
    for path in sorted(i18n.glob("*.tsv")):
        if path.name in NOT_CATALOGS:
            continue
        have = set(rows(path))
        lacks = [r for r in wanted if r not in have]
        if lacks:
            result[path.stem] = lacks
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--i18n-dir", default=str(ROOT / "i18n"))
    args = ap.parse_args()
    result = missing(Path(args.i18n_dir))
    for code, lacks in result.items():
        print(f"{code}: {len(lacks)} row(s) missing, e.g.")
        for context, source in lacks[:5]:
            print(f"    {context} | {source[:70]}")
    if result:
        print(f"{len(result)} catalog(s) lack rows of en.tsv: run "
              "`python tools/i18n/translate.py --all` on main and commit the catalogs "
              "(RELEASING.md).")
        return 1
    print("every catalog has every row of en.tsv")
    return 0


if __name__ == "__main__":
    sys.exit(main())
