"""Fail when a website language lacks a text the English site shows (a release gate, beside
tools/i18n/complete_check.py for the app's catalogs).

    python tools/website/site_complete_check.py [--no-build]

The English site is built as translate_site.py builds it: as it is today and as it will be the day
Cargo.toml's version is released. Every text of either is looked up in each language's catalog
(i18n/site/<lang>.json, the languages of sitei18n.LANGS); a text a catalog lacks shows in English
on that language's pages. Exit 1 when any language lacks one, or when a build couldn't read
GitHub: the parts it left out (download rows, the contributors) can't be checked then
(GITHUB_TOKEN raises GitHub's hourly limit). The fix: `python tools/website/translate_site.py
--all` on main, then commit i18n/site (RELEASING.md). Needs: pip install -r
tools/website/requirements.txt.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sitei18n as si  # noqa: E402
import translate_site as ts  # noqa: E402


def missing(rows: dict[str, dict], codes: list[str]) -> dict[str, list[str]]:
    """{language code: [English text, ...]} of the texts each catalog lacks, in `rows` order."""
    out = {}
    for code in codes:
        cat = si.Catalog(code)
        lacks = [r["seg"].text for r in rows.values() if cat.get(r["seg"]) is None]
        if lacks:
            out[code] = lacks
    return out


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--no-build", action="store_true",
                    help="read target/site as it is (fails: release day's pages aren't in it)")
    args = ap.parse_args(argv)
    rows, gaps = ts.english_rows(build=not args.no_build)
    result = missing(rows, [c for c, *_ in si.LANGS])
    for code, lacks in result.items():
        print(f"{code}: {len(lacks)} of {len(rows)} text(s) missing, e.g.")
        for text in lacks[:5]:
            print(f"    {text[:90]}")
    if gaps:
        print("the English site was built without " + "; ".join(gaps) + ", so their texts can't "
              "be checked (set GITHUB_TOKEN when GitHub's hourly limit ran out)")
    if result:
        print(f"{len(result)} language(s) lack texts of the site: run "
              "`python tools/website/translate_site.py --all` on main and commit i18n/site "
              "(RELEASING.md).")
    # collect() always adds the site's own words and the script's texts, so "no pages" shows as no
    # row that came from a page (review of #3489: an empty target/site passed with 50 texts).
    no_pages = not any(r.get("page") != "every page" for r in rows.values())
    if no_pages:
        print("the English site has no page texts: target/site holds no pages (a failed build?)")
    if result or gaps or no_pages:
        return 1
    print(f"every language has every text of the site ({len(rows)} texts, {len(si.LANGS)} languages)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
