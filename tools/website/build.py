#!/usr/bin/env python3
"""Builds misterdownloadmanager.com into target/site (GitHub Pages publishes it, .github/workflows/
pages.yml). No framework: website/ holds the hand-written home page, styles, scripts and assets;
website/content/ the pages written as Markdown (FAQ, legal); the rest comes from the repository
itself so the site never drifts from it: docs/*.md become the help pages, CHANGELOG.md the news
page, i18n/languages.tsv the languages page. Every page gets the shared header and footer, its
own title, description, canonical address, social card and structured data, and goes into
sitemap.xml.

    python tools/website/build.py            # build target/site
    python tools/website/build.py --serve    # build, then serve it on http://127.0.0.1:8765

The repository's stars, forks and open issues are read from GitHub's API while building (with
GITHUB_TOKEN when set), so visitors' browsers never call GitHub; offline, the numbers are left
out. Every page carries the Statcounter visit counter; MDM_SITE_NO_STATS=1 leaves it out of a
local build so previews aren't counted. The browser stores' users and ratings, and the site's
own star ratings, are read again too (tallies.py), the last known ones kept in
website/content/stores.json and ratings.json for a build that can't read them.

Needs: pip install markdown
"""
from __future__ import annotations

import datetime
import functools
import html
import json
import os
import re
import shutil
import sys
import urllib.error
import urllib.parse
import urllib.request
from html import unescape
from pathlib import Path

import markdown

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import barcode  # noqa: E402
import fonts  # noqa: E402  (tools/website/fonts.py: the fonts for scripts Archivo lacks, per language)
import contributors  # noqa: E402  (tools/contributors.py: the people the site thanks)
import vitrine  # noqa: E402  (tools/website/vitrine.py: the lightbox and dialogs, website/vitrine/)
import sitei18n  # noqa: E402
import tallies  # noqa: E402  (tools/website/tallies.py: the stores' figures and our own ratings)
import pagemd  # noqa: E402  (tools/website/pagemd.py: each page as Markdown)
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import version as mdm_version  # noqa: E402  (tools/release/version.py: Cargo.toml's version)
import seo_check  # noqa: E402  (tools/website/seo_check.py: titles, sitemaps, structured data)
import agents  # noqa: E402  (tools/website/agents.py: robots.txt, the API catalog, the MCP server card)

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "website"
CONTENT = WEB / "content"
OUT = ROOT / "target" / "site"
SITE = "https://misterdownloadmanager.com"
REPO = "https://github.com/anefzaoui/misterdownloadmanager"
# The Firefox add-on's listing (crates/ipc/src/extension.rs FIREFOX_PAGE): {{AMO}} in pages, and
# <!--@amo--> for its Add to Firefox button.
AMO = "https://addons.mozilla.org/firefox/addon/mister-download-manager/"
# The extension's listing in the Chrome Web Store (crates/ipc/src/extension.rs STORE_ID), for
# Chrome, Edge, Brave, Opera and Vivaldi: {{CWS}} in pages; <!--@stores--> is both buttons.
CWS = "https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp"
# The creator's GitHub Sponsors page: the header, the footer and the home page's Support MDM
# (the app's Help menu and About, the extension's popup and .github/FUNDING.yml point there too).
SPONSORS = "https://github.com/sponsors/anefzaoui"
# Our own star ratings (website/ratings/: a Cloudflare Worker, set up as its README.md says): the
# Worker's address and the site's Turnstile key, both public. Empty until the Worker is deployed:
# the site then shows no rating widget and gives no rating in its structured data.
# MDM_RATINGS_API and MDM_TURNSTILE_SITEKEY stand in for them to try a local Worker (`npm run
# dev`), whose test ratings are then never written to website/content/ratings.json.
RATINGS_API_LIVE = "https://ratings.misterdownloadmanager.com/api/ratings"
TURNSTILE_SITEKEY_LIVE = "0x4AAAAAAGPdSmAxeZS1XKuZ"
RATINGS_API = os.environ.get("MDM_RATINGS_API", RATINGS_API_LIVE)
# The same Worker's live figures for the home page's tallies (website/ratings/src/stats.js: the
# downloads from GitHub, the add-on's users); MDM_STATS_API stands in for it (a local Worker), "" for none.
STATS_API_LIVE = "https://ratings.misterdownloadmanager.com/api/stats"
STATS_API = os.environ.get("MDM_STATS_API", STATS_API_LIVE)
TURNSTILE_SITEKEY = os.environ.get("MDM_TURNSTILE_SITEKEY", TURNSTILE_SITEKEY_LIVE)
NAME = "Mister Download Manager"
# Cargo.toml's version (tools/release/version.py), and the next release as the site announces it:
# main between releases is a pre-release of it (0.6.0-pre.1 -> 0.6.0), a release has none. What is
# in the source but not in a download yet says "Coming with version <this>" (coming_banner(): the
# feature pages, the Themes page, the features' tiles), shown for a feature whose `since` is this
# version or later. The release itself (Cargo.toml says 0.6.0) clears it, and every banner goes
# at once; a published release at or past it hides them too.
CARGO = mdm_version.current()
CARGO_VERSION = CARGO.display
UPCOMING = CARGO.base if CARGO.pre is not None and os.environ.get("MDM_SITE_RELEASED") != "1" else ""


def github(path: str):
    """GET api.github.com/<path> as JSON, or None (offline, rate-limited)."""
    req = urllib.request.Request(f"https://api.github.com/{path}", headers={
        "Accept": "application/vnd.github+json", "User-Agent": "misterdownloadmanager-site"})
    if os.environ.get("GITHUB_TOKEN"):
        req.add_header("Authorization", f"Bearer {os.environ['GITHUB_TOKEN']}")
    try:
        with urllib.request.urlopen(req, timeout=15) as r:
            return json.load(r)
    except Exception as e:  # noqa: BLE001 — the site builds without the numbers
        print(f"github {path}: {e}", file=sys.stderr)
        return None


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):  # noqa: D102 — hand the redirect back unfollowed
        return None


def latest_tag_from_web() -> dict:
    """The latest published release's tag, from github.com/<repo>/releases/latest's redirect
    ("/releases/tag/v0.6.0"): the same release the API's releases/latest names, read from the
    website, which the API's request limit doesn't touch (the repository's GITHUB_TOKEN runs out
    of it in busy hours, and the build must not publish wrong download links). {} when it can't
    be read; only the tag is known then (no asset sizes)."""
    req = urllib.request.Request(f"{REPO}/releases/latest", method="HEAD",
                                 headers={"User-Agent": "misterdownloadmanager-site"})
    try:
        urllib.request.build_opener(_NoRedirect).open(req, timeout=15)
    except urllib.error.HTTPError as e:
        loc = e.headers.get("Location", "") if e.code in (301, 302, 303, 307, 308) else ""
        m = re.search(r"/releases/tag/([^/?#]+)$", loc)
        if m:
            print(f"the latest release's tag read from github.com instead: {m.group(1)}", file=sys.stderr)
            return {"tag_name": urllib.parse.unquote(m.group(1))}
    except Exception as e:  # noqa: BLE001
        print(f"github.com releases/latest: {e}", file=sys.stderr)
    return {}


# MDM_SITE_RELEASED=1: the site as it will be the day Cargo.toml's version is released (its
# banner says "is here", every file of the release counts as published; no release is read from GitHub).
# For a local look and for translating that day's words before it (translate_site.py); never
# deployed: on GitHub's runners the build refuses it, unless MDM_SITE_NOT_DEPLOYED=1 says the
# pages are only read (translate_site.py's English builds, as the release workflow's
# site_complete_check.py makes them).
RELEASE_PREVIEW = os.environ.get("MDM_SITE_RELEASED") == "1"
if RELEASE_PREVIEW and os.environ.get("GITHUB_ACTIONS") and os.environ.get("MDM_SITE_NOT_DEPLOYED") != "1":
    sys.exit("error: MDM_SITE_RELEASED=1 is a local preview of a release that isn't out; never deployed")
LATEST = ({"tag_name": f"v{mdm_version.current().base}", "assets": []} if RELEASE_PREVIEW else
          github(f"repos/{REPO.split('github.com/')[1]}/releases/latest") or latest_tag_from_web())

# What this build couldn't read from GitHub, by name: each one leaves words off the pages (the
# download rows of files not known to be published, the contributors' sections, the
# maintainer's links). MDM_SITE_GAPS=<file> (translate_site.py, tools/website/site_complete_check.py)
# gets them as a JSON list: a build with gaps doesn't show every text the site has, so it never
# decides which translations are unused or complete.
GAPS: list[str] = []
if not RELEASE_PREVIEW and not LATEST.get("assets"):
    GAPS.append("the latest release's files")


def published_version() -> str:
    """The latest published release's version: what the download links and the version shown
    point at. Cargo.toml's is ahead of it between a merged version bump and its release's
    files (release.yml rebuilds the site once they are published). Not known: on GitHub's
    runners (GITHUB_ACTIONS) the build stops, as Cargo.toml's version would deploy download
    links that don't exist yet; built here (offline), Cargo.toml's, with a warning."""
    tag = LATEST.get("tag_name", "").lstrip("v")
    if tag:
        return tag
    if os.environ.get("GITHUB_ACTIONS"):
        sys.exit(
            "error: the latest release couldn't be read from GitHub (see above), so the site "
            "isn't built: with Cargo.toml's version "
            f"({CARGO_VERSION}) its download links could point at files not published yet."
        )
    print(
        f"warning: the latest release couldn't be read from GitHub; the download links use "
        f"Cargo.toml's version ({CARGO_VERSION}), which may not be published yet",
        file=sys.stderr,
    )
    return CARGO_VERSION


def setup_size() -> str:
    """The x64 Windows installer's size as the label shows it ("12.4 MB"), or "" offline."""
    for a in LATEST.get("assets", []):
        if a.get("name") == f"MisterDownloadManager-{VERSION}-setup.exe":
            return f"{a['size'] / 1_000_000:.1f} MB"
    return ""


def published(tail: str) -> bool:
    """Whether the latest published release has MisterDownloadManager-<version>-<tail> (the
    Windows on ARM, 32-bit Windows and Linux on ARM files come from version 0.6.0)."""
    name = f"MisterDownloadManager-{VERSION}-{tail}"
    return any(a.get("name") == name for a in LATEST.get("assets", []))


def mac_file(arch: str) -> str:
    """The .dmg for a Mac with `arch` (arm64, x86_64): one per processor (#25), named without
    "-experimental" from version 0.6.0 (tools/installer/build-macos.sh), with it in a release from
    before, or the one universal .dmg of a release from before that."""
    names = {a.get("name") for a in LATEST.get("assets", [])}
    for tail in (f"macos-{arch}.dmg", f"macos-{arch}-experimental.dmg", "macos-universal-experimental.dmg"):
        if f"MisterDownloadManager-{VERSION}-{tail}" in names:
            return f"{RELEASE}-{tail}"
    # The release's list isn't known (offline): the name its version had.
    return f"{RELEASE}-macos-{arch}" + ("-experimental" if contributors.vparts(VERSION) < contributors.vparts("0.6.0") else "") + ".dmg"


def linux_file(ext: str) -> str:
    """The Linux file ending in `ext` (.AppImage, .deb, .rpm, .tar.gz): named without
    "-experimental" from the release after 0.2.4 (tools/installer/build-linux.sh), with it in a
    release from before."""
    old = f"MisterDownloadManager-{VERSION}-linux-x86_64-experimental{ext}"
    if any(a.get("name") == old for a in LATEST.get("assets", [])):
        return f"{RELEASE}-linux-x86_64-experimental{ext}"
    return f"{RELEASE}-linux-x86_64{ext}"


VERSION = published_version()
SETUP_SIZE = setup_size()
TODAY = datetime.date.today().isoformat()
RELEASE = f"{REPO}/releases/download/v{VERSION}/MisterDownloadManager-{VERSION}"
# The Android app's full edition: one APK for every phone, MisterDownloadManager-<version>-android-
# universal.apk (the download page shows the name's end, as here).
APK = "universal.apk"
FILES = {
    "setup": f"{RELEASE}-setup.exe",
    "portable": f"{RELEASE}-portable.zip",
    "zip": f"{RELEASE}-x64.zip",
    "dmg_arm64": mac_file("arm64"),
    "dmg_intel": mac_file("x86_64"),
    "appimage": linux_file(".AppImage"),
    "deb": linux_file(".deb"),
    "rpm": linux_file(".rpm"),
    "tar": linux_file(".tar.gz"),
    # The other processors' (tools/installer/build.ps1 -Arch, build-linux.sh on ARM).
    "setup_arm64": f"{RELEASE}-setup-arm64.exe",
    "portable_arm64": f"{RELEASE}-portable-arm64.zip",
    "zip_arm64": f"{RELEASE}-arm64.zip",
    "setup_x86": f"{RELEASE}-setup-x86.exe",
    "portable_x86": f"{RELEASE}-portable-x86.zip",
    "zip_x86": f"{RELEASE}-x86.zip",
    # Windows 7 SP1's own build (build.ps1 -Windows7, docs/windows-7.md).
    "setup_win7_x64": f"{RELEASE}-setup-win7-x64.exe",
    "portable_win7_x64": f"{RELEASE}-portable-win7-x64.zip",
    "zip_win7_x64": f"{RELEASE}-win7-x64.zip",
    "setup_win7_x86": f"{RELEASE}-setup-win7-x86.exe",
    "portable_win7_x86": f"{RELEASE}-portable-win7-x86.zip",
    "zip_win7_x86": f"{RELEASE}-win7-x86.zip",
    "appimage_arm64": f"{RELEASE}-linux-arm64.AppImage",
    "deb_arm64": f"{RELEASE}-linux-arm64.deb",
    "rpm_arm64": f"{RELEASE}-linux-arm64.rpm",
    "tar_arm64": f"{RELEASE}-linux-arm64.tar.gz",
    # The Android app's full edition (android/RELEASING.md; from version 0.6.0): one universal
    # APK, every processor's libraries in it (build.py APK). 0.6.0 and 0.6.1 also had one APK per
    # processor; the site links the universal one only.
    "apk_universal": f"{RELEASE}-android-{APK}",
    "chromium": f"{RELEASE}-extension-chromium.zip",
    "sums": f"{REPO}/releases/download/v{VERSION}/SHA256SUMS.txt",
    "sums_sig": f"{REPO}/releases/download/v{VERSION}/SHA256SUMS.txt.sig",
}

if RELEASE_PREVIEW:
    # Every file the release will have, as published (each FILES address's file name).
    LATEST["assets"] = [{"name": url.rsplit("/", 1)[1]} for url in FILES.values()]

# Every page built, for the sitemap: (path, priority).
PAGES: list[tuple[str, str]] = []
# Each page's sources in the repository (path -> files): its sitemap <lastmod> is the day the newest
# of them was last committed. A page made from data that changes by itself (the contributors,
# GitHub's numbers) has none, and no <lastmod>: Google uses lastmod only while it is accurate.
SOURCES: dict[str, list[str]] = {}


DATED = ["docs", "website", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md", "LICENSE", "i18n/languages.tsv"]


@functools.cache
def git_dates() -> dict[str, tuple[str, str]]:
    """Each file's (first, last) commit day (YYYY-MM-DD) under DATED; the last is today for one
    changed and not yet committed. {} in a shallow clone (its one commit would date every file)
    or without git. Read once per build, even when there are no dates."""
    import subprocess
    def run(*args: str) -> str:
        return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True,
                              encoding="utf-8", check=True).stdout
    try:
        if run("rev-parse", "--is-shallow-repository").strip() == "true":
            print("warning: a shallow clone: the sitemap gives no lastmod (fetch-depth: 0 gives them)",
                  file=sys.stderr)
            return {}
        dates: dict[str, tuple[str, str]] = {}
        day = ""
        # Newest commit first: a file's first line is its last change, its last line its first.
        for line in run("log", "--format=%x00%cs", "--name-only", "--no-renames", "--", *DATED).splitlines():
            if line.startswith("\0"):
                day = line[1:]
            elif line:
                dates[line] = (day, dates[line][1] if line in dates else day)
        for line in run("status", "--porcelain", "--", *DATED).splitlines():
            f = line[3:].strip().strip('"')
            dates[f] = (dates[f][0] if f in dates else TODAY, TODAY)
        return dates
    except (OSError, subprocess.CalledProcessError):
        return {}


def lastmods() -> dict[str, str]:
    """path -> the day its page last changed in the repository (SOURCES), for the sitemap."""
    dates = git_dates()
    out = {}
    for path, files in SOURCES.items():
        days = [dates[f][1] for f in files if f in dates]
        if days:
            out[path] = max(days)
    return out
# For llms.txt and llms-full.txt: the help pages as Markdown (path, title, description, text)
# and the FAQ (question, path, answer), as the builders read them.
DOCS_MD: list[tuple[str, str, str, str]] = []
FAQ_MD: list[tuple[str, str, str]] = []

# The visit counter (privacy.md says what it records). Statcounter's own code, as given.
STATCOUNTER = """<!-- Default Statcounter code for Mister Download Manager
https://misterdownloadmanager.com/ -->
<script type="text/javascript">
var sc_project=13364153;
var sc_invisible=1;
var sc_security="c94415aa";
</script>
<script type="text/javascript"
src="https://www.statcounter.com/counter/counter.js"
async></script>
<noscript><div class="statcounter"><a title="Web Analytics"
href="https://statcounter.com/" target="_blank"><img
class="statcounter"
src="https://c.statcounter.com/13364153/0/c94415aa/1/"
alt="Web Analytics"
referrerPolicy="no-referrer-when-downgrade"></a></div></noscript>
<!-- End of Statcounter Code -->"""


def stats_code() -> str:
    return "" if os.environ.get("MDM_SITE_NO_STATS") == "1" else STATCOUNTER


def short_num(n: int) -> str:
    return f"{n / 1000:.1f}k".replace(".0k", "k") if n >= 1000 else str(n)


def repo_stats() -> dict[str, str]:
    """The repository's numbers for the header pill and the open-source card; empty offline."""
    slug_ = REPO.split("github.com/")[1]
    repo = github(f"repos/{slug_}")
    if not repo:
        return {}
    issues = github(f"search/issues?q=repo:{slug_}+type:issue+state:open&per_page=1")
    out = {
        "stars": short_num(repo.get("stargazers_count", 0)),
        "forks": short_num(repo.get("forks_count", 0)),
        "watchers": short_num(repo.get("subscribers_count", 0)),
        # The exact figure, for the home page's star band (star_band): written the page language's
        # way by main.js, and refreshed there from the ratings Worker's /api/stats.
        "stars_n": str(repo.get("stargazers_count", 0)),
    }
    if issues is not None:
        out["issues"] = short_num(issues.get("total_count", 0))
    return out


STATS: dict[str, str] = {}

# The people who made MDM possible (tools/contributors.py), read once per build: everyone, and the
# releases for each one's own. None when GitHub can't be read: the home page then leaves its
# section out, /contributors.html says so, and the News page thanks nobody (with a warning).
CREW: list[dict] | None = None
CREW_RELEASES: list[dict] | None = None
# The maintainer, /contributors.html's first section (contributors.maintainer()); None: no figures.
LEAD: dict | None = None


def load_crew() -> None:
    global CREW, CREW_RELEASES, LEAD
    LEAD = contributors.maintainer()
    CREW = contributors.everyone()
    CREW_RELEASES = contributors.releases() if CREW is not None else None
    if CREW is None:
        print("warning: the contributors couldn't be read from GitHub; the site is built without "
              "them (set GITHUB_TOKEN if the rate limit ran out)", file=sys.stderr)
        GAPS.append("the contributors")
    elif CREW_RELEASES is None:
        # The people read but not the releases: the News page's thanks and "since version" go.
        GAPS.append("the releases list")
    if LEAD is None:
        GAPS.append("the maintainer's profile")


def write_gaps() -> None:
    """GAPS into the file MDM_SITE_GAPS names, if it names one."""
    if os.environ.get("MDM_SITE_GAPS"):
        Path(os.environ["MDM_SITE_GAPS"]).write_text(json.dumps(GAPS), "utf-8")


def face(p: dict, size: int, href: str = "") -> str:
    """One contributor's round photo, linked to their GitHub profile (or `href`: the home page's
    row opens /contributors.html); the login is the link's name, shown over the photo on hover
    and focus (never translated)."""
    return (f'<li translate="no"><a class="face" href="{esc(href or p["profile"])}"><img src="{esc(contributors.avatar(p["avatar"], size * 2))}" '
            f'width="{size}" height="{size}" alt="" loading="lazy" decoding="async">'
            f'<span class="face-name">{esc(p["login"])}</span></a></li>')


def faces(people: list[dict], size: int = 56) -> str:
    """Round photos of `people` (a release on the News page), row under row."""
    return f'<ul class="faces" style="--face: {size}px" role="list">{"".join(face(p, size) for p in people)}</ul>'


def people_count(n: int) -> str:
    """"26 people", the number kept out of the text to translate (one text for every count)."""
    return f'<span translate="no">{n}</span> {"person" if n == 1 else "people"}'


# How many photos the home page's row shows, by the screen's width (styles.css .pile, the same
# breakpoints): (from this width up, photos). The rest are "+N", which opens /contributors.html.
PILE_TIERS = [(0, 7), (561, 11), (1200, 15)]


def crew_lead() -> str:
    """The home page's maker, above the thanks: his photo and name (real text, for search
    engines too), both opening /contributors.html's first section, and his GitHub."""
    lead = LEAD or {"login": contributors.MAINTAINER, "name": "Ahmed Nefzaoui", "avatar": "",
                    "profile": f"https://github.com/{contributors.MAINTAINER}"}
    pic = (f'<a class="lead-mini-pic" href="/contributors.html#crew-lead" tabindex="-1" aria-hidden="true">'
           f'<img src="{esc(contributors.avatar(lead["avatar"], 96))}" width="48" height="48" alt="" loading="lazy" decoding="async"></a>'
           if lead["avatar"] else "")
    return (f'<div class="lead-mini">{pic}<p>Created and maintained by '
            f'<a class="lead-mini-name" href="/contributors.html#crew-lead" translate="no">{esc(lead["name"])}</a>'
            f'<a class="lead-mini-gh" href="{esc(lead["profile"])}" rel="me noopener" title="GitHub">'
            f'<svg aria-hidden="true"><use href="#i-github"/></svg><span class="sr-only">{esc(lead["name"])} on GitHub</span></a></p></div>')


def platforms_strip() -> str:
    """The systems MDM runs on, above the maker on the home page: the README's strip
    (docs/images/platforms.svg, the one source for both), straight on the board in one row, each
    logo in board text (styles.css .runs-on) with its name under it; on a phone the names are the
    hover title and screen-reader text. A field: "Runs on" over the row. The names are the
    systems' own, never translated."""
    svg = (ROOT / "docs" / "images" / "platforms.svg").read_text(encoding="utf-8")
    items = re.findall(r'<g transform="translate\([\d.]+,[\d.]+\) scale\([\d.]+\)">(.*?)</g>'
                       r'<text[^>]*>([^<]+)</text>', svg, re.S)
    if not items:
        sys.exit("error: docs/images/platforms.svg: no logo and name pairs found")
    li = "".join(f'<li title="{esc(name)}"><svg viewBox="0 0 24 24" aria-hidden="true">{paths}</svg>'
                 f'<span>{esc(name)}</span></li>' for paths, name in items)
    # translate="no" on the list, a block: sitei18n skips inline elements' (an Arabic "Android"
    # came through on the name's own span) and their title attributes.
    return (f'<dl class="runs-on"><div><dt>Runs on</dt>'
            f'<dd><ul class="runs-on-list" role="list" translate="no">{li}</ul></dd></div></dl>')


def crew_pile() -> str:
    """The home page's thanks, on the board beside the hero's label (under the window; after the
    label on a phone): "Made possible by these amazing humans", a row of round photos, overlapping,
    and "+N" for the ones the row has no room for; then the tallies (what they made)."""
    if not CREW:
        board = tallies_board()
        return f'<div class="parcel-crew">\n          {platforms_strip()}\n          {crew_lead()}\n          {board}\n        </div>'
    n = len(CREW)
    shown = max(cap for _, cap in PILE_TIERS)
    # "+N" for each width where the row is full: its count there, and only there.
    more = "".join(f'<span class="pile-n pile-n-{cap}">+{n - cap}</span>' for _, cap in PILE_TIERS if n > cap)
    more_li = (f'<li class="pile-more"><a href="/contributors.html"><span translate="no" dir="ltr">{more}</span> '
               f'<span class="sr-only">Everyone who helped</span></a></li>' if more else "")
    full = " ".join(f"pile-full-{cap}" for _, cap in PILE_TIERS if n > cap)
    return f"""<div class="parcel-crew">
          {platforms_strip()}
          {crew_lead()}
          <p class="crew-title" id="crew-title">Made possible by these amazing humans</p>
          <ul class="faces pile {full}" style="--face: 44px" role="list" aria-labelledby="crew-title">{"".join(face(p, 44, "/contributors.html") for p in CREW[:shown])}{more_li}</ul>
          <p class="crew-fine">{people_count(n)} who sent a pull request, reported a problem or joined a conversation on GitHub. <a href="/contributors.html">Meet them all</a></p>
          {tallies_board()}
        </div>"""


def esc(s: str) -> str:
    return html.escape(s, quote=True)


# The tallies under the crew: split-flap counters of the downloads from GitHub and the browser add-on's
# users (styles.css .tallies, main.js). The build bakes in the latest figures it could read
# (tallies.py: DOWNLOADS, STORES), so without scripts, or with the Worker down, they show those;
# main.js flips them up from zero once in view, to the Worker's live figures (STATS_API) when it
# answers in time, else to these. Each figure: the source(s) it adds up (the Worker's names).
TALLIES = [
    ("downloads", ("downloads",), "Downloads"),
    ("addon", ("chrome", "firefox"), "Browser add-on users"),
]


def baked_figures() -> dict:
    """{source: {value, fetched}} as the Worker answers, from the figures this build read."""
    out = {}
    if DOWNLOADS.get("total"):
        out["downloads"] = {"value": DOWNLOADS["total"], "fetched": DOWNLOADS.get("checked", "")}
    for key in ("chrome", "firefox"):
        s = STORES.get(key) or {}
        if s.get("users"):
            out[key] = {"value": s["users"], "fetched": s.get("checked", "")}
    return out


def flap_tiles(n: int) -> str:
    """The figure as the board shows it at rest, English digits (main.js writes it the page
    language's way): a paper tile per digit, the separators between them on the board."""
    return "".join(f'<span class="flap"><span class="flap-face">{c}</span></span>' if c.isdigit()
                   else f'<span class="flap-sep">{c}</span>' for c in f"{n:,}")


def tallies_board() -> str:
    baked = baked_figures()
    rows = []
    for key, sources, name in TALLIES:
        if not all(src in baked for src in sources):
            continue
        n = sum(baked[src]["value"] for src in sources)
        rows.append(f'<div class="tally" data-sum="{" ".join(sources)}"><dt>{name}</dt>'
                    f'<dd><span class="sr-only" translate="no" data-tally-text>{n:,}</span>'
                    f'<span class="flaps" aria-hidden="true" translate="no" dir="ltr">{flap_tiles(n)}</span></dd></div>')
    if not rows:
        return ""
    days = sorted(v["fetched"][:10] for v in baked.values() if v.get("fetched"))
    day = days[0] if days else TODAY
    data = esc(json.dumps(baked, separators=(",", ":")))
    return (f'<div class="tallies-board" data-tallies data-api="{esc(STATS_API)}" data-baked="{data}">'
            f'<dl class="tallies">{"".join(rows)}</dl>'
            f'<p class="tallies-fine">From GitHub, the Chrome Web Store and Firefox Add-ons. '
            f'As of <time datetime="{day}" translate="no" dir="ltr" data-tally-day>{day}</time></p></div>')


def github_slug(text: str, separator: str = "-") -> str:
    """A heading's id as GitHub makes it, so a docs link such as `options.md#proxy--socks` works
    on GitHub and here alike: lower case, punctuation dropped (letters of every script, digits,
    `-` and `_` kept), each space a dash, runs of dashes kept."""
    return re.sub(r"[^\w\- ]", "", text.strip().lower()).replace(" ", separator)


def old_aliases(out: str) -> str:
    """Each heading whose GitHub id differs from the id this site gave it before (Python
    Markdown's own: ASCII only, a run of dashes made one) keeps that one reachable too, for the
    links already out there (`options.html#proxy-socks`)."""
    from markdown.extensions.toc import slugify

    def alias(m: re.Match) -> str:
        text = html.unescape(re.sub(r"<[^>]+>", "", m.group(3)))
        old = slugify(text, "-")
        # A heading with an id of its own (`{#not-running}`) never had another.
        if not old or old == m.group(2) or not m.group(2).startswith(github_slug(text)):
            return m.group(0)
        # Before the heading, not inside it: the heading's text stays one segment, translated
        # as it was (sitei18n).
        return f'<span id="{esc(old)}" class="anchor-alias"></span>{m.group(0)}'

    return re.sub(r'(<h[1-6] id="([^"]*)">)(.*?)(</h[1-6]>)', alias, out, flags=re.S)


def md(text: str) -> str:
    out = markdown.markdown(
        text, extensions=["tables", "fenced_code", "toc", "attr_list", "sane_lists", "md_in_html"],
        extension_configs={"toc": {"permalink": False, "slugify": github_slug}},
    )
    out = old_aliases(out)
    # A table wider than the column scrolls inside its own box, not the page (#169).
    return re.sub(r"<table\b.*?</table>", lambda m: f'<div class="table-wrap">{m.group(0)}</div>', out, flags=re.S)


def plain(text: str) -> str:
    """Markdown or HTML to one line of plain text (descriptions)."""
    text = re.sub(r"<[^>]+>", "", text)
    text = re.sub(r"!\[[^\]]*\]\([^)]*\)", "", text)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[*_`>#]", "", text)
    return " ".join(html.unescape(text).split())


def clip(text: str, n: int = 158) -> str:
    text = plain(text)
    if len(text) <= n:
        return text
    cut = text[: n - 1].rsplit(" ", 1)[0].rstrip(",;:—-")
    return cut + "…"


# ---- The frame every page shares ---------------------------------------------------------------

ICONS = """<svg width="0" height="0" class="defs" aria-hidden="true">
  <symbol id="os-windows" viewBox="0 0 24 24"><path d="M2 4.6 10 3.5v7.9H2zM11 3.4 22 2v9.4H11zM2 12.4h8v7.9l-8-1.1zM11 12.4h11V22l-11-1.5z"/></symbol>
  <symbol id="os-macos" viewBox="0 0 24 24"><path d="M12.152 6.896c-.948 0-2.415-1.078-3.96-1.04-2.04.027-3.91 1.183-4.961 3.014-2.117 3.675-.546 9.103 1.519 12.09 1.013 1.454 2.208 3.09 3.792 3.039 1.52-.065 2.09-.987 3.935-.987 1.831 0 2.35.987 3.96.948 1.637-.026 2.676-1.48 3.676-2.948 1.156-1.688 1.636-3.325 1.662-3.415-.039-.013-3.182-1.221-3.22-4.857-.026-3.04 2.48-4.494 2.597-4.559-1.429-2.09-3.623-2.324-4.39-2.376-2-.156-3.675 1.09-4.61 1.09zM15.53 3.83c.843-1.012 1.4-2.427 1.245-3.83-1.207.052-2.662.805-3.532 1.818-.78.896-1.454 2.338-1.273 3.714 1.338.104 2.715-.688 3.559-1.701"/></symbol>
  <symbol id="os-linux" viewBox="0 0 24 24"><path d="M12 1.5c-2.6 0-4.3 2-4.3 4.6 0 1.4.3 2.3-.6 3.6C5.6 11.9 4.6 14 4.6 16.3c0 3.2 3.1 5.7 7.4 5.7s7.4-2.5 7.4-5.7c0-2.3-1-4.4-2.5-6.6-.9-1.3-.6-2.2-.6-3.6 0-2.6-1.7-4.6-4.3-4.6z"/><path d="M12 9.6c-2.4 0-4.1 2.9-4.1 6.2 0 2.6 1.8 4.4 4.1 4.4s4.1-1.8 4.1-4.4c0-3.3-1.7-6.2-4.1-6.2z" fill="var(--paper)"/><circle cx="10.5" cy="5.6" r=".95" fill="var(--paper)"/><circle cx="13.5" cy="5.6" r=".95" fill="var(--paper)"/><path d="M10.3 7.3h3.4L12 9.2z" fill="#f2b630"/><path d="M3.6 21.6c.4-2.2 2.6-3.3 4.6-2.3-.2 2-2.6 3.3-4.6 2.3zm16.8 0c-.4-2.2-2.6-3.3-4.6-2.3.2 2 2.6 3.3 4.6 2.3z" fill="#f2b630"/></symbol>
  <symbol id="os-android" viewBox="0 -31 152 152"><path d="M151.025 85.224q-.071-.464-.147-.92a75.665 75.665 0 0 0-7.546-22.597 76.5 76.5 0 0
    0-5.511-8.995 76 76 0 0 0-8.322-9.808 76.034 76.034 0 0 0-13.398-10.626q.042-.074.085-.148 2.286-3.948 4.572-7.897l4.47-7.712a3946 3946 0 0 0
    3.208-5.54q.38-.658.604-1.355a6.97 6.97 0 0 0-.652-5.702 6.9 6.9 0 0 0-2.406-2.398 7 7 0 0 0-2.954-.95 7 7 0 0 0-2.376.206 6.93 6.93 0 0 0-4.22
    3.227q-1.606 2.77-3.208 5.54l-4.47 7.712c-1.523 2.634-3.05 5.263-4.573
    7.897q-.25.43-.5.865c-.232-.092-.46-.184-.692-.272-8.398-3.205-17.511-4.958-27.036-4.958q-.39-.001-.78.004A75.7 75.7 0 0 0 50.977
    25q-1.317.46-2.608.968-.234-.404-.467-.806-2.286-3.95-4.573-7.897l-4.47-7.713a4385 4385 0 0 1-3.208-5.54A6.93 6.93 0 0 0 29.055.58a6.9 6.9 0 0
    0-2.954.95 6.92 6.92 0 0 0-3.157 4.185 6.96 6.96 0 0 0 .703 5.27l3.208 5.54 4.47 7.713c1.523 2.634 3.05 5.263 4.573
    7.897.01.022.025.044.036.066a76.3 76.3 0 0 0-13.527 10.711 76.5 76.5 0 0 0-8.322 9.808 75.4 75.4 0 0 0-5.51 8.995 75.7 75.7 0 0 0-7.546 22.597
    76.038 76.038 0 0 0-.581 4.247h151a77 77 0 0 0-.434-3.327z"/><path fill="var(--paper)" d="M115.225 67.663c3.022-2.012
    3.461-6.668.981-10.4-2.48-3.73-6.939-5.123-9.96-3.11-3.021 2.012-3.46 6.668-.98 10.4 2.479 3.73 6.938 5.123 9.959 3.11M46.762 64.564c2.48-3.73
    2.04-8.387-.98-10.4-3.022-2.012-7.481-.619-9.96 3.112s-2.041 8.387.98 10.4 7.48.62 9.96-3.112"/></symbol>
  <symbol id="i-github" viewBox="0 0 24 24"><path d="M12 .5a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2c-3.2.7-3.88-1.37-3.88-1.37-.52-1.33-1.28-1.69-1.28-1.69-1.05-.71.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.69 0-1.26.45-2.29 1.19-3.09-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.63 1.59.23 2.76.11 3.05.74.8 1.19 1.83 1.19 3.09 0 4.42-2.69 5.39-5.26 5.68.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .5z"/></symbol>
  <symbol id="i-star" viewBox="0 0 24 24"><path d="M12 2.8l2.84 5.76 6.36.92-4.6 4.49 1.08 6.33L12 17.31l-5.68 2.99 1.08-6.33-4.6-4.49 6.36-.92z"/></symbol>
  <symbol id="i-star-line" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round" d="M12 2.8l2.84 5.76 6.36.92-4.6 4.49 1.08 6.33L12 17.31l-5.68 2.99 1.08-6.33-4.6-4.49 6.36-.92z"/></symbol>
  <symbol id="i-fork" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M6 3v4a4 4 0 0 0 4 4h4a4 4 0 0 0 4-4V3M12 11v10"/><circle cx="6" cy="4" r="2"/><circle cx="18" cy="4" r="2"/><circle cx="12" cy="20" r="2"/></symbol>
  <symbol id="i-issue" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="12" cy="12" r="2.2"/></symbol>
  <symbol id="i-chevron" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" d="M6 9l6 6 6-6"/></symbol>
  <symbol id="i-out" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M7 17L17 7M9 7h8v8"/></symbol>
  <symbol id="i-edit" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4"/></symbol>
  <symbol id="i-code" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 4l-3 16"/></symbol>
  <symbol id="i-heart" viewBox="0 0 24 24"><path d="M12 20.5s-8.5-5-8.5-11A4.5 4.5 0 0 1 12 6.6a4.5 4.5 0 0 1 8.5 2.9c0 6-8.5 11-8.5 11z"/></symbol>
  <symbol id="i-seal" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 3l7 3v5.5c0 4.3-2.9 7.9-7 9.5-4.1-1.6-7-5.2-7-9.5V6zM9 12l2 2 4-4"/></symbol>
  <symbol id="i-tag" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" d="M3 12V4h8l10 10-8 8z"/><circle cx="7.5" cy="8.5" r="1.5"/></symbol>
  <symbol id="i-moon" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/></symbol>
  <symbol id="i-clock" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></g></symbol>
  <symbol id="i-plus" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M12 5v14M5 12h14"/></symbol>
  <symbol id="i-copy" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/></g></symbol>
  <symbol id="i-arrow" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5 12h14M13 6l6 6-6 6"/></symbol>
  <symbol id="i-sun" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></g></symbol>
  <symbol id="p-https" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8 10.5V8a4 4 0 0 1 8 0v2.5M12 14.5v2.5"/></g></symbol>
  <symbol id="p-ftp" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7h6l2 2h10v10H3z"/><path d="M12 16v-5m-2.5 2.5L12 11l2.5 2.5"/></g></symbol>
  <symbol id="p-torrent" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="5" r="2.2"/><circle cx="5" cy="17" r="2.2"/><circle cx="19" cy="17" r="2.2"/><path d="M10.8 6.9 6.2 15M13.2 6.9 17.8 15M7.2 17h9.6"/></g></symbol>
  <symbol id="p-magnet" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4v8a6 6 0 0 0 12 0V4h-4v8a2 2 0 0 1-4 0V4z"/><path d="M6 8h4M14 8h4"/></g></symbol>
  <symbol id="p-proxy" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l8 3v6c0 4.5-3.4 8-8 9-4.6-1-8-4.5-8-9V6z"/><path d="M9 12h6m-2-2 2 2-2 2"/></g></symbol>
  <symbol id="p-pac" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 4c-2 0-2 1.5-2 3s0 3-2 5c2 2 2 3.5 2 5s0 3 2 3M16 4c2 0 2 1.5 2 3s0 3 2 5c-2 2-2 3.5-2 5s0 3-2 3"/></g></symbol>
  <symbol id="p-import" viewBox="0 0 24 24"><g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v11m-4-4 4 4 4-4"/><path d="M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/></g></symbol>
</svg>"""

NAV = [
    ("Features", "/features/", "features"),
    ("Themes", "/themes.html", "themes"),
    ("Download", "/download.html", "download"),
    ("Help", "/help/", "help"),
    ("Guides", "/help/how-to.html", "guides"),
    ("FAQ", "/faq/", "faq"),
    ("Benchmark", "/benchmark.html", "bench"),
    ("News", "/news.html", "news"),
]


def gh_pill(cls: str = "gh-pill") -> str:
    """The GitHub link with its star count (when known): header, hero, open-source card."""
    stars = STATS.get("stars")
    count = f'<span class="gh-count">{stars}</span>' if stars else ""
    return (f'<a class="{cls}" href="{REPO}" aria-label="Mister Download Manager on GitHub'
            f'{f", {stars} stars" if stars else ""}">'
            f'<svg aria-hidden="true"><use href="#i-github"/></svg><span class="gh-label">GitHub</span>{count}</a>')


def os_menu() -> str:
    """The split download button's list: every system and file (hero, final call)."""
    rows = [
        ("windows", "Windows installer", "setup.exe · Windows 10 and 11", FILES["setup"]),
        ("windows", "Windows portable", "portable.zip · runs from a folder or USB stick", FILES["portable"]),
        ("macos", "macOS Apple Silicon", ".dmg · M1 and later", FILES["dmg_arm64"]),
        ("macos", "macOS Intel", ".dmg · Macs with an Intel processor", FILES["dmg_intel"]),
        ("linux", "Linux AppImage", "any distribution", FILES["appimage"]),
        ("linux", "Linux .deb / .rpm", "Debian, Ubuntu · Fedora, openSUSE", "/download.html#linux"),
        # The phone: Play's edition (no YouTube downloads, Play's rules) and the full one, the
        # universal APK that works on any phone (the only one a release has).
        ("android", "Android · Google Play", "No YouTube downloads" + ("" if PLAY_LISTING else " · coming soon"), PLAY_HREF if PLAY_LISTING else ""),
        ("android", "Android · APK", "Full version · works on any phone"
         + ("" if apk_out() else f" · with version {ANNOUNCE[1]}"), apk_href() if apk_out() else "/download.html#android"),
    ]
    items = "".join(
        f'<li{" class=\"split-droid\"" if os_ == "android" and label.endswith("Play") else ""}><a{f" href=\"{href}\"" if href else " class=\"is-off\" aria-disabled=\"true\""}>'
        f'<svg class="os-ico" aria-hidden="true"><use href="#os-{os_}"/></svg>'
        f'<span><b>{label}</b><small>{sub}</small></span></a></li>' for os_, label, sub, href in rows)
    return (f'<ul class="split-menu" role="list">{items}'
            f'<li class="split-all"><a href="/download.html">All files, extensions and checksums →</a></li></ul>')


def split_button(extra_class: str = "") -> str:
    """Download for <your system>, with the other systems under its arrow."""
    return f"""<div class="split{extra_class}">
          <a class="btn btn-go split-main" href="/download.html" data-os-cta>
            <svg class="os-ico" aria-hidden="true"><use href="#os-windows" data-os-cta-icon/></svg>
            <span data-os-label>Download for Windows</span>
          </a>
          <details class="split-more">
            <summary class="btn btn-go" aria-label="Other systems and files"><svg aria-hidden="true"><use href="#i-chevron"/></svg></summary>
            {os_menu()}
          </details>
        </div>"""


def amo_button(extra_class: str = "") -> str:
    """Add to Firefox: the add-on's listing on addons.mozilla.org, drawn in line (never green:
    green is Download's), with Firefox's own logo; in words, so it's translated (Mozilla's badge
    is an English picture)."""
    return (f'<a class="btn btn-line store-btn{extra_class}" href="{AMO}">'
            '<img src="/assets/browsers/firefox.svg" width="22" height="22" alt=""> Add to Firefox</a>')


def cws_button(extra_class: str = "") -> str:
    """Add to Chrome: the extension's listing in the Chrome Web Store (Edge, Brave, Opera and
    Vivaldi install from it too), drawn as Add to Firefox is."""
    return (f'<a class="btn btn-line store-btn{extra_class}" href="{CWS}">'
            '<img src="/assets/browsers/chrome.svg" width="22" height="22" alt=""> Add to Chrome</a>')


# The stores' users and ratings (tallies.stores(), read at every build; the last known when a
# store can't be read): {"chrome": {users, rating, ratings, checked}, "firefox": {...}}.
STORES: dict[str, dict] = {}
# The site's own ratings (tallies.ratings()): {average, count, distribution, checked}.
RATINGS: dict = {}
# GitHub's downloads (tallies.downloads(), read at every build): {total, checked}.
DOWNLOADS: dict = {}


def num(value: float, dec: int = 0, plus: bool = False) -> str:
    """A number for people: kept out of the text to translate (one text for every value) and
    written the page language's way by main.js (data-num); English digits without scripts."""
    attrs = f' data-num="{value}"' + (f' data-dec="{dec}"' if dec else "") + (" data-plus" if plus else "")
    return f'<span class="num" translate="no"{attrs}>{value:,.{dec}f}{"+" if plus else ""}</span>'


def floor_figure(n: int, digits: int = 2) -> int:
    """`n` rounded down to its first `digits` digits (8,353 -> 8,300): what "8,300+" promises."""
    if n < 10 ** digits:
        return n
    step = 10 ** (len(str(n)) - digits)
    return n // step * step


def stars(value: float, cls: str = "") -> str:
    """Five stars filled to `value` out of 5, in ink: empty ones tinted, the filled ones over them,
    clipped from the start side (styles.css .stars; right to left too). For the eye only."""
    one = '<svg viewBox="0 0 24 24"><use href="#i-star"/></svg>'
    fill = max(0.0, min(100.0, value / 5 * 100))
    return (f'<span class="stars{" " + cls if cls else ""}" style="--fill: {fill:.1f}%" aria-hidden="true" translate="no">'
            f'<span class="stars-row">{one * 5}</span><span class="stars-row stars-on">{one * 5}</span></span>')


def ratings_count(n: int) -> str:
    """"65 ratings", the number kept out of the text to translate."""
    return f'{num(n)} {"rating" if n == 1 else "ratings"}'


def store_score(key: str) -> str:
    """A store's rating and users under its button, linked to its listing: "4.9 · 65 ratings ·
    200,000+ users" behind the stars, as the store showed them on the day `checked`."""
    s = STORES.get(key) or {}
    if not s:
        return ""
    href = CWS if key == "chrome" else AMO
    users = f'{num(floor_figure(s["users"]), plus=True)} {"users" if key == "chrome" else "daily users"}'
    rating = (f'{stars(s["rating"])}<b>{num(round(s["rating"], 1), 1)}</b><span class="sr-only"> out of 5, </span>'
              if s["ratings"] else "")
    return (f'<a class="store-score" href="{href}">{rating}'
            f'<span class="store-score-fine">{ratings_count(s["ratings"])} · {users}</span></a>')


def stores_checked() -> str:
    """The day the stores' figures shown were read (the older of the two)."""
    days = sorted(s.get("checked", "") for s in STORES.values() if s.get("checked"))
    return days[0] if days else ""


def store_pick(key: str) -> str:
    """A store's button with its rating and users under it."""
    button = cws_button() if key == "chrome" else amo_button()
    return f'<div class="store-pick">{button}{store_score(key)}</div>'


def stores_asof() -> str:
    day = stores_checked()
    return (f'<p class="store-asof">Ratings and users as the stores showed them on '
            f'<time datetime="{day}" translate="no">{day}</time></p>' if day else "")


def store_buttons() -> str:
    """Both stores' buttons side by side, each with its rating and users: Firefox's, then the
    Chrome Web Store's; the day the figures were read under them."""
    return f'<div class="store-set"><div class="store-btns">{store_pick("firefox")}{store_pick("chrome")}</div>{stores_asof()}</div>'


# ---- The coming release, the stars, the Android app's two editions -----------------------------

# The banner over every page's header while this version is still to come (upcoming()): what it
# brings, its three biggest changes for users (CHANGELOG.md's Unreleased section), and a star.
# Hidden for good by its close button (main.js, localStorage "mdm-ann" = this version, read before
# the first paint by THEME_SCRIPT, so a hidden banner never flashes). The release clears it.
ANNOUNCE = ("0.6.0", "0.6")


def announce_state() -> str:
    """"soon" while ANNOUNCE's version is still to come (UPCOMING), "out" while the latest
    published release is that version, else "" (the banner is gone). Switches by itself with the
    release the build reads, so the banner needs no edit on release day."""
    if upcoming() == ANNOUNCE[0]:
        return "soon"
    if vparts(VERSION) == vparts(ANNOUNCE[0]):
        return "out"
    return ""


def announce_key() -> str:
    """What the close button remembers: each state is dismissed on its own, so someone who hid
    "on its way" still sees "is here"."""
    return ANNOUNCE[0] + ("-out" if announce_state() == "out" else "")


def announce_bar() -> str:
    """A paper label in warm yellow over the header (the owner's choice: it must look like a
    banner, unlike anything else on the page), the same yellow in dark mode: a NEW stamp inked at
    its start, the news in dark ink, a perforated lower edge (styles.css .ann)."""
    state = announce_state()
    if not state:
        return ""
    feats = '<span class="ann-feats">with <a href="/android.html">the Android app</a>, videos over every connection, and Windows and Linux on ARM.</span>'
    if state == "out":
        head_ = f"<b>Version {ANNOUNCE[1]} is here</b>"
        acts = (f'<a class="ann-star" href="/download.html">Download it</a> <span aria-hidden="true">·</span> '
                f'<a class="ann-star" href="{REPO}">Star it on GitHub</a>')
        label = "News"
    else:
        head_ = f"<b>Version {ANNOUNCE[1]} is on its way</b>"
        acts = f'<a class="ann-star" href="{REPO}">Star it on GitHub and stay tuned</a>'
        label = "Coming next"
    return f"""<aside class="ann" aria-label="{label}" data-ann="{announce_key()}">
    <div class="wrap ann-inner">
      <span class="ann-stamp">New</span>
      <p class="ann-text">{head_} {feats} {acts}</p>
      <button class="icon-btn ann-x" type="button" aria-label="Hide this notice" title="Hide" hidden><svg aria-hidden="true" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M6 6l12 12M18 6 6 18"/></svg></button>
    </div>
  </aside>"""


def star_band() -> str:
    """Under the home page's first view: the ask, set large, and GitHub's star button drawn at the
    same size, with the repository's real star count (the build's, then main.js asks the ratings
    Worker's /api/stats again). The mark is GitHub's own, unchanged, in black or white, as a link
    to the project (brand.github.com/foundations/logo). Without a count, the button alone."""
    n = int(STATS.get("stars_n") or 0)
    count = (f'<span class="star-n"><svg aria-hidden="true"><use href="#i-star-line"/></svg>'
             f'<span class="num" translate="no" data-num="{n}" data-stars="{n}">{n:,}</span>'
             f'<span class="sr-only"> stars</span></span>' if n else "")
    api = f' data-stats-api="{esc(STATS_API)}"' if STATS_API else ""
    return f"""<section class="sec star-sec" id="star" aria-labelledby="star-title">
      <div class="wrap star-inner">
        <h2 id="star-title" class="star-head">Like it? Give it a star.</h2>
        <a class="star-btn" href="{REPO}"{api}><span class="star-act"><svg class="gh-mark" aria-hidden="true"><use href="#i-github"/></svg>Star</span>{count}</a>
        <p class="star-fine">A star on GitHub costs nothing and helps other people find MDM. It's how a free project without an advertising budget gets seen.</p>
      </div>
    </section>"""


# Google Play: the app's listing, once it is public. Until then "", and every Google Play badge on
# the site (home, Android page, download page, the download menu) leads to the Android page's
# "stay tuned" section with "Coming soon" beside it. The day the listing is public, this one line
# sends them all to it and the "Coming soon" tags go.
PLAY_LISTING = ""
PLAY_HREF = PLAY_LISTING or "/android.html#get-it"

# Google's own badge per site language (website/assets/play/, SOURCES.txt), unchanged. Google
# draws it in two layouts: these four with an empty margin round a smaller badge, the others
# filling the file's width; styles.css sizes each by the badge, so all are as tall on the page.
PLAY_PADDED = {"en", "ar", "fa", "bn"}

def apk_out() -> bool:
    """Whether the latest published release has the full edition's APK (from version 0.6.0;
    android-release.yml attaches it, then rebuilds the site: tools/android/attach-release.mjs)."""
    return published(f"android-{APK}")


def apk_href() -> str:
    """The universal APK once a release has it; until then the releases, where it will be."""
    return FILES["apk_universal"] if apk_out() else f"{REPO}/releases"


def play_badge() -> str:
    """Google's "Get it on Google Play" badge, Google's file unchanged (English here; sitei18n
    gives each language its own, see per_language()), at its required size and clear space."""
    img = ('<img class="play-img play-pad" src="/assets/play/en.png" width="646" height="250" '
           'alt="Get it on Google Play" decoding="async">')
    if not PLAY_LISTING:
        # No listing yet: the badge is drawn greyed out and is not a link (aria-disabled), with the
        # "Coming soon" sticker beside it (get_android). The day PLAY_LISTING is set it is live.
        return f'<span class="play-badge play-off" aria-disabled="true" role="img" aria-label="Google Play: coming soon">{img}</span>'
    return f'<a class="play-badge" href="{PLAY_HREF}">{img}</a>'


def apk_button() -> str:
    """The APK's button, drawn to match the Play badge (same shape, height and weight, black, a
    grey rim): Google's Android robot (CC BY 3.0, credited where it is shown) and two lines, the
    small one in caps as the badge's "GET IT ON" is."""
    return (f'<a class="apk-btn" href="{apk_href()}">'
            f'<img class="apk-robot" src="/assets/android/android-head.svg" width="152" height="89" alt="">'
            f'<span class="apk-words"><small>Download the APK</small><b>Full version</b></span></a>')


def coming_soon_tag(text: str) -> str:
    """A small Coming sticker beside a button (never on it): dashed, in transit, never green."""
    return f'<span class="soon-tag"><svg aria-hidden="true"><use href="#i-clock"/></svg>{text}</span>'


def get_android(where: str = "board") -> str:
    """The Android app's two editions as two real buttons, the one shared component on the home
    page, the Android page and the download page (`where`: "board" on the blue, "sheet" on label
    stock): Google's Play badge with "Coming soon" beside it until the listing is public, and the
    APK's matching button; under each, what sets it apart, with a Fluent emoji (the owner's choice,
    website/assets/emoji/SOURCES.txt: loudly crying for Play, which can't download from YouTube by
    Play's rules, heart-eyes for the APK);
    then "Which one?" in one sentence."""
    play_tag = "" if PLAY_LISTING else coming_soon_tag("Coming soon")
    apk_tag = "" if apk_out() else coming_soon_tag(f"With version {ANNOUNCE[1]}")
    return f"""<div class="getapp getapp-{where}">
          <div class="getapp-opt">
            <div class="getapp-row">{play_badge()}{play_tag}</div>
            <p class="getapp-note"><img class="getapp-face" src="/assets/emoji/loudly-crying-face.webp" width="64" height="64" alt="">No YouTube downloads</p>
          </div>
          <div class="getapp-opt">
            <div class="getapp-row">{apk_button()}{apk_tag}</div>
            <p class="getapp-note"><img class="getapp-face" src="/assets/emoji/smiling-face-with-heart-eyes.webp" width="64" height="64" alt="">YouTube downloads too</p>
          </div>
          <p class="getapp-which"><b>Which one?</b> If you download from YouTube, take the APK. Everything else is the same in both.</p>
        </div>"""


def android_credits() -> str:
    """The trademark and licence lines that go wherever the badge and the robot are shown."""
    return ("Google Play and the Google Play logo are trademarks of Google LLC; Android is a "
            "trademark of Google LLC. The Android robot is reproduced or modified from work created "
            "and shared by Google and used according to terms described in the "
            '<a href="https://creativecommons.org/licenses/by/3.0/">Creative Commons 3.0 Attribution License</a>.')


def android_files() -> str:
    """The download page's Android rows: the full edition's one APK (universal, any phone), then
    Google Play. Links only to a file a release has; before that, the name, and the "Coming with
    version" tag on the block (no dead links)."""
    label = (f'<a class="file" href="{FILES["apk_universal"]}">{APK}</a>' if apk_out()
             else f'<span class="file">{APK}</span>')
    rows = [f'<div><dt>{label}</dt><dd>Full version: works on any phone or tablet</dd></div>']
    play = (f'<a href="{PLAY_HREF}">Google Play</a>' if PLAY_LISTING
            else '<span class="file is-off" aria-disabled="true">Google Play</span>')
    rows.append(f'<div><dt>{play}</dt><dd>Everything except downloads '
                f'from YouTube{"" if PLAY_LISTING else "; coming soon"}</dd></div>')
    return "\n              ".join(rows)


def per_language(doc: str, code: str) -> str:
    """What a page in language `code` gets of its own beyond its words: the fonts for its
    script, only there (fonts.py), and Google's Play badge in its language."""
    doc = doc.replace('<link rel="stylesheet" href="/styles.css">',
                      f'<link rel="stylesheet" href="/styles.css">\n  {fonts.head_links(code)}'.rstrip(), 1)
    if code != "en" and (WEB / "assets" / "play" / f"{code}.png").is_file():
        layout = "play-pad" if code in PLAY_PADDED else "play-full"
        doc = doc.replace('<img class="play-img play-pad" src="/assets/play/en.png"',
                          f'<img class="play-img {layout}" src="/assets/play/{code}.png"')
    return doc


def per_language_pages(available: dict[str, list[str]]) -> None:
    """per_language() on every page sitei18n.localize wrote, each in its language. Done here, after
    it, so sitei18n.py (which the app's help.rs reads) doesn't change for the website alone."""
    for path, codes in available.items():
        for code in codes:
            page = sitei18n.file_of(OUT, path if code == "en" else sitei18n.lang_path(path, code))
            if page.is_file():
                doc = page.read_text("utf-8")
                new = per_language(doc, code)
                if new != doc:
                    page.write_text(new, "utf-8", newline="\n")


# ---- Home: goals, then proof (website/content/source-0-6/home-blocks-0-6.md) ----------------------
# Seven blocks, each a goal in plain words, the items that keep it (each a link to its page), and
# its proof: a few seconds of the real app (muted, looping, only while in view, main.js) over its
# still frame, the only thing shown to visitors who asked for less motion or have no scripts.

GOALS_MD = WEB / "content" / "source-0-6" / "home-blocks-0-6.md"
# Each block's proof: its folder in website/assets/goals/ (website/assets/goals/SOURCES.txt), the
# clip's smaller version for phones ("" for a still), and what its still frame shows.
GOAL_MEDIA = {
    "never-die": ("b1-never-dies", "-720", "MDM's window: a download whose link expired, and the small window that waits for its new address from the browser"),
    "video": ("b2-video", "", "Download video from a page: every quality with its file type, codec, frame rate and size"),
    "torrents": ("b3-torrents", "-720", "Add torrent: a torrent's files, each with a tick and its size, and the folder they go to"),
    "phone": ("b4-phone", "-540", "MDM on a phone: Add a link, with a file's address, its folder and Start download"),
    "fast": ("b5-fast", "-720", "A download's progress window: its speed, the time left, and each connection's part of the file"),
    "works": ("b6-works-your-way", "-720", "The inside of a ZIP file: its files with their sizes, three of them ticked to download"),
    "free": ("b7-free-open", "-720", "About Mister Download Manager: its version, its licence (the GNU GPL), and links to the source code"),
}


def goal_blocks() -> list[dict]:
    """The blocks of GOALS_MD: their headline, their plain lines and their items."""
    _, body = front(GOALS_MD.read_text("utf-8"))
    body = re.sub(r"<!--.*?-->", "", body, flags=re.S)
    blocks = []
    for m in re.finditer(r"^## (.+?) \{#([\w-]+)\}\n(.*?)(?=^## |\Z)", body, re.M | re.S):
        title, key, text = m.groups()
        lines, items = [], []
        for raw in text.strip().splitlines():
            s = raw.strip()
            # The clip's brief, a note to the builder, the link to What's new: not the block's words.
            if not s or s.startswith(("Clip ", "(")) or " -> " in s:
                continue
            if s.startswith("- "):
                it = re.fullmatch(r"- (.+?) \((/[^)\s]*)\)", s)
                if not it:
                    sys.exit(f"{GOALS_MD.name}: an item without its link: {s}")
                words, href = it.groups()
                existing = " [existing]" in words
                head, sep, rest = words.replace(" [existing]", "").partition(": ")
                items.append({"title": head, "text": (rest[:1].upper() + rest[1:]) if sep else "", "href": href,
                              "existing": existing})
            else:
                lines.append(s)
        if key not in GOAL_MEDIA:
            sys.exit(f"{GOALS_MD.name}: block {key} has no picture in GOAL_MEDIA")
        blocks.append({"key": key, "title": title, "lines": " ".join(lines), "items": items})
    return blocks


def goal_media(key: str) -> str:
    """A block's proof, in the frame the site's theme picks (mist by day, navy by night)."""
    folder, small, alt = GOAL_MEDIA[key]
    base = f"/assets/goals/{folder}/"
    if not small:  # a still: no clip was made for it
        imgs = ""
        for t in ("light", "dark"):
            w, h = image_size(WEB / "assets" / "goals" / folder / f"still-{t}.webp")
            imgs += (f'<img class="for-{t}" src="{base}still-{t}.webp" srcset="{base}still-{t}.webp 1x, '
                     f'{base}still-{t}@2x.webp 2x" width="{w}" height="{h}" alt="{esc(alt)}" loading="lazy" decoding="async">')
        return f'<figure class="goal-media goal-still" data-lightbox><span class="goal-frame">{imgs}</span></figure>'
    w, h = image_size(WEB / "assets" / "goals" / folder / "poster-light.webp")
    imgs = "".join(f'<img class="for-{t}" src="{base}poster-{t}.webp" width="{w}" height="{h}" alt="{esc(alt)}" '
                   f'loading="lazy" decoding="async">' for t in ("light", "dark"))
    return f"""<figure class="goal-media" data-clip="{folder}" data-small="{small}">
          <span class="goal-frame">{imgs}<video class="goal-clip" width="{w}" height="{h}" muted loop playsinline preload="none" aria-hidden="true" tabindex="-1"></video></span>
          <button type="button" class="goal-toggle" aria-pressed="false" hidden><svg class="goal-pause" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z"/></svg><svg class="goal-play" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5.5v13a1 1 0 0 0 1.5.86l11-6.5a1 1 0 0 0 0-1.72l-11-6.5A1 1 0 0 0 8 5.5z"/></svg><span class="sr-only">Pause the clip</span></button>
        </figure>"""


def goals_section() -> str:
    """The home page's goals, then proof; the "In MDM now" marks and the note on what is still
    to come go with UPCOMING's release."""
    soon = upcoming()
    out = []
    for i, b in enumerate(goal_blocks()):
        items = "".join(
            f'<li><a href="{esc(it["href"])}"><b>{esc(it["title"])}</b>'
            + (f'<span>{esc(it["text"])}</span>' if it["text"] else "")
            + ('<em class="goal-now">In MDM now</em>' if it["existing"] and soon else "")
            + '<svg class="goal-arrow" aria-hidden="true"><use href="#i-arrow"/></svg></a></li>'
            for it in b["items"])
        cls = "goal" + (" flip" if i % 2 else "") + (" goal-tall" if b["key"] == "phone" else "") \
            + (" goal-narrow" if not GOAL_MEDIA[b["key"]][1] else "")
        out.append(f"""      <article class="{cls}" id="goal-{b["key"]}" aria-labelledby="goal-{b["key"]}-title">
        <div class="goal-text">
          <h2 id="goal-{b["key"]}-title">{esc(b["title"])}</h2>
          <p class="goal-line">{esc(b["lines"])}</p>
          <ul class="goal-items" role="list">{items}</ul>
        </div>
        {goal_media(b["key"])}
      </article>""")
    note = (f'<p class="coming coming-section goals-coming"><svg aria-hidden="true"><use href="#i-clock"/></svg>'
            f'<span><b>Most of this comes with version {soon}</b> <small>It is in the source code now. '
            f'What is in the download today is marked In MDM now.</small></span></p>') if soon else ""
    return f"""<section class="sec goals" id="goals" aria-label="What MDM does for you">
      <div class="wrap">
        {note}
{chr(10).join(out)}
        <p class="goals-more"><a href="/whats-new-0-6.html"><span>Everything new in 0.6</span><svg aria-hidden="true"><use href="#i-arrow"/></svg></a></p>
      </div>
    </section>"""


# ---- Feature pages' pictures: the slots their Markdown marks -----------------------------------
# A slot is a comment where a picture goes (`<!-- slot <page>/<id>: shot <name>.webp, light and
# dark (what it shows). Alt: "..." -->`); it shows once website/assets/features/<name>-light.webp
# is there (with -dark and @2x), framed for its theme, and stays a comment until then.
SLOT = re.compile(r'<!-- slot [\w-]+/F\d+: shot ([\w-]+)\.webp\b[^>]*?Alt: "([^"]+)" -->')


def slot_figures(body: str) -> str:
    def fig(m: re.Match) -> str:
        name, alt = m.groups()
        imgs = ""
        for t in ("light", "dark"):
            size = image_size(WEB / "assets" / "features" / f"{name}-{t}.webp")
            if not size:
                return m.group(0)
            src = f"/assets/features/{name}-{t}"
            imgs += (f'<img class="for-{t}" src="{src}.webp" srcset="{src}.webp 1x, {src}@2x.webp 2x" '
                     f'width="{size[0]}" height="{size[1]}" alt="{esc(alt)}" loading="lazy" decoding="async">')
        return f'\n<figure class="feature-fig">{imgs}</figure>\n'
    return SLOT.sub(fig, body)


# ---- What's new in 0.6 (website/content/source-0-6/whats-new-0-6.md) -------------------------------

WHATS_NEW_MD = WEB / "content" / "source-0-6" / "whats-new-0-6.md"
WHATS_NEW = "/whats-new-0-6.html"
WHATS_NEW_LINK = f'<a href="{WHATS_NEW}">What&#39;s new in 0.6</a>'


def whats_new_groups() -> list[dict]:
    _, body = front(WHATS_NEW_MD.read_text("utf-8"))
    body = re.sub(r"<!--.*?-->", "", body, flags=re.S)
    groups = []
    for g in re.finditer(r"^## (.+?) \{#([\w-]+)\}\n(.*?)(?=^## |\Z)", body, re.M | re.S):
        name, key, text = g.groups()
        head = text.strip().split("\n\n", 1)[0]
        items = []
        for it in re.finditer(r"^### (.+?) \{#(f\d+)\}\n\n(.+?)\n\n\*(Coming in 0\.6|Already in MDM)\*([^\n]*)",
                              text, re.M | re.S):
            title, fid, line, mark, rest = it.groups()
            parts = [p.strip() for p in rest.split(" · ") if p.strip()]
            on = next((p for p in parts if not p.startswith("[")), "")
            link = next((re.fullmatch(r"\[(.+?)\]\((.+?)\)", p) for p in parts if p.startswith("[")), None)
            items.append({"id": fid, "title": title, "line": " ".join(line.split()), "new": mark.startswith("Coming"),
                          "on": "" if on == "other" else on, "link": link.groups() if link else None})
        if not items:
            sys.exit(f"{WHATS_NEW_MD.name}: group {key} has no items")
        groups.append({"key": key, "name": name, "line": "" if head.startswith("###") else " ".join(head.split()),
                       "items": items})
    return groups


def build_whats_new() -> None:
    meta, _ = front(WHATS_NEW_MD.read_text("utf-8"))
    groups = whats_new_groups()
    total = sum(len(g["items"]) for g in groups)
    soon = upcoming()
    chips = "".join(f'<li><a href="#{g["key"]}">{esc(g["name"])}<span translate="no">{len(g["items"])}</span></a></li>'
                    for g in groups)
    secs = []
    for g in groups:
        items = []
        for it in g["items"]:
            tag = (coming_banner("tag") if it["new"] else
                   ('<span class="wn-already">Already in MDM</span>' if soon else ""))
            on = f'<span class="wn-on">{esc(it["on"])}</span>' if it["on"] else ""
            more = (f'<a class="wn-more" href="{esc(it["link"][1])}">{esc(it["link"][0])}'
                    f'<svg aria-hidden="true"><use href="#i-arrow"/></svg></a>') if it["link"] else ""
            items.append(f'<li class="wn-item" id="{it["id"]}"><h3>{esc(it["title"])}</h3><p>{esc(it["line"])}</p>'
                         f'<p class="wn-meta">{tag}{on}{more}</p></li>')
        line = f'<p class="wn-group-line">{esc(g["line"])}</p>' if g["line"] else ""
        secs.append(f"""      <section class="wn-group" id="{g["key"]}" aria-labelledby="{g["key"]}-title" data-wn-group>
        <div class="wn-group-head"><h2 id="{g["key"]}-title">{esc(g["name"])}</h2>{line}</div>
        <ul class="wn-list" role="list">{"".join(items)}</ul>
      </section>""")
    lede = ("Version 0.6 is in the source code now, not in the download yet. What is marked Coming arrives "
            "with it; what is marked Already in MDM is in the download today." if soon else
            f"Everything version 0.6 brought, grouped by what it does for you: {total} things in all.")
    fine = "Nothing here is a promise for every site: sites change."
    trail = [("Home", "/"), ("What's new in 0.6", WHATS_NEW)]
    body = f"""{page_head("What's new in 0.6", lede, trail, fine)}
    <div class="wrap whats-new">
      <div class="wn-tools" data-wn-search hidden>
        <label class="wn-search"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="M10.5 3a7.5 7.5 0 0 1 5.96 12.05l4.25 4.24-1.42 1.42-4.24-4.25A7.5 7.5 0 1 1 10.5 3zm0 2a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11z"/></svg><span class="sr-only">Search what's new</span><input type="search" placeholder="Search: subtitles, proxy, phone…" autocomplete="off" spellcheck="false"></label>
        <p class="wn-count" aria-live="polite" data-total="{total}"></p>
      </div>
      <nav class="wn-chips" aria-label="Groups"><ul role="list">{chips}</ul></nav>
      <p class="wn-empty" hidden>Nothing here matches that. Try another word, or clear the search.</p>
{chr(10).join(secs)}
    </div>"""
    ld = [crumbs_ld(trail), {"@context": "https://schema.org", "@type": "WebPage", "name": meta["title"],
                             "description": meta["description"], "inLanguage": "en",
                             "about": {"@type": "SoftwareApplication", "name": NAME}}]
    write(WHATS_NEW, f'{meta["title"]} — {NAME}', meta["description"], body, jsonld=ld, priority="0.8",
          src=[WHATS_NEW_MD.relative_to(ROOT).as_posix()])


def header(section: str = "") -> str:
    links = "\n        ".join(
        f'<a href="{href}"{" aria-current=\"page\"" if key == section else ""}>{label}</a>'
        for label, href, key in NAV
    )
    return f"""<a class="skip-link" href="#main">Skip to content</a>
  {ICONS}
  {announce_bar()}
  <header class="top">
    <div class="wrap top-inner">
      <a class="brand" href="/">
        <img src="/assets/logo-64.png" width="34" height="34" alt="">
        <span>{NAME}</span>
      </a>
      <nav class="nav" aria-label="Main">
        {links}
      </nav>
      <div class="top-actions">
        <!--@langs-->
        <button class="icon-btn theme" type="button" aria-label="Switch between light and dark" title="Light / dark">
          <svg class="for-light-i" aria-hidden="true"><use href="#i-moon"/></svg><svg class="for-dark-i" aria-hidden="true"><use href="#i-sun"/></svg>
        </button>
        <a class="icon-btn top-gh" href="{REPO}" aria-label="Mister Download Manager on GitHub" title="GitHub"><svg aria-hidden="true"><use href="#i-github"/></svg></a>
        <a class="icon-btn top-sponsor" href="{SPONSORS}" aria-label="Sponsor the creator on GitHub" title="Sponsor"><svg aria-hidden="true"><use href="#i-heart"/></svg></a>
        <a class="btn btn-go top-dl" href="/download.html">Download</a>
        <details class="menu">
          <summary class="icon-btn" aria-label="Menu"><svg aria-hidden="true" viewBox="0 0 24 24"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M4 7h16M4 12h16M4 17h16"/></svg></summary>
          <nav class="menu-panel" aria-label="Main">
            {links}
            <a href="/android.html">Android</a>
            <a href="/languages.html">Languages</a>
            <a href="/contributing.html">Contribute</a>
            <a href="{REPO}">GitHub</a>
            <a href="{SPONSORS}">Sponsor</a>
          </nav>
        </details>
      </div>
    </div>
  </header>
  {HEADER_FIT}"""


# Right after the header, before the first paint: the header gives up, one step at a time, what
# doesn't fit its row in this language at this width (the Sponsor heart, then some spacing, then
# the links for the menu, then the language's name beside its flag), so no language runs past the
# page (#168). The media queries in styles.css are the floor, and all there is without scripts.
HEADER_FIT = """<script>
    (function () {
      var top = document.currentScript.previousElementSibling, row = top.firstElementChild;
      var steps = ['fit-sponsor', 'fit-tight', 'fit-menu', 'fit-flag'];
      // Its pieces, end to end, against the row's content box (overflow into the padding counts).
      function over() {
        var s = getComputedStyle(row), lo = Infinity, hi = -Infinity;
        for (var k = row.firstElementChild; k; k = k.nextElementSibling) {
          var b = k.getBoundingClientRect();
          if (b.width) { lo = Math.min(lo, b.left); hi = Math.max(hi, b.right); }
        }
        return hi - lo > row.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) + 0.5;
      }
      function fit() {
        for (var i = 0; i < steps.length; i++) top.classList.remove(steps[i]);
        for (var j = 0; j < steps.length && over(); j++) top.classList.add(steps[j]);
      }
      fit();
      if (window.ResizeObserver) new ResizeObserver(fit).observe(row);
      // Archivo may arrive after this runs (or start loading only once laid out): fit again then.
      if (document.fonts) { document.fonts.ready.then(fit); document.fonts.addEventListener('loadingdone', fit); }
    })();
  </script>"""


def footer() -> str:
    year = datetime.date.today().year
    return f"""<footer class="foot">
    <div class="wrap">
      <div class="foot-cols">
        <div class="foot-brand">
          <a class="brand" href="/"><img src="/assets/logo-64.png" width="34" height="34" alt=""><span>{NAME}</span></a>
          <p class="foot-tag">The download manager you already know, rebuilt to be faster. Free, open source and written from scratch in Rust.</p>
          <a class="text-link foot-star" href="{REPO}"><svg aria-hidden="true"><use href="#i-star"/></svg> Star it on GitHub</a>
          <a class="text-link foot-star" href="{SPONSORS}"><svg aria-hidden="true"><use href="#i-heart"/></svg> Sponsor the creator</a>
        </div>
        <div>
          <h2>Product</h2>
          <ul>
            <li><a href="/download.html">Download</a></li>
            <li><a href="/download.html#windows">Windows</a></li>
            <li><a href="/download.html#macos">macOS</a></li>
            <li><a href="/download.html#linux">Linux</a></li>
            <li><a href="/android.html">Android</a></li>
            <li><a href="/download.html#extension">Browser extension</a></li>
            <li><a href="/features/">Features</a></li>
            <li><a href="/themes.html">Themes</a></li>
            <li><a href="/benchmark.html">Benchmark</a></li>
            <li><a href="/idm-alternative.html">Free IDM alternative</a></li>
          </ul>
        </div>
        <div>
          <h2>Help</h2>
          <ul>
            <li><a href="/help/">User guide</a></li>
            <li><a href="/help/#tutorials">Tutorials</a></li>
            <li><a href="/faq/">FAQ</a></li>
            <li><a href="/help/troubleshooting.html">Troubleshooting</a></li>
            <li><a href="/safety.html">Is it safe?</a></li>
            <li><a href="/help/keyboard-shortcuts.html">Keyboard shortcuts</a></li>
            <li><a href="/languages.html">Languages</a></li>
          </ul>
        </div>
        <div>
          <h2>Project</h2>
          <ul>
            <li><a href="{REPO}">Source code</a></li>
            <li><a href="{REPO}/issues">Issues</a></li>
            <li><a href="{REPO}/issues/new?template=bug.yml">Report a bug</a></li>
            <li><a href="{REPO}/releases">Releases</a></li>
            <li><a href="/news.html">What's new</a></li>
            <li><a href="/contributing.html">Contributing</a></li>
            <li><a href="/contributors.html">Contributors</a></li>
            <li><a href="/press.html">Press and mentions</a></li>
            <li><a href="/news.xml">News feed</a></li>
            <li><a href="/agents.html">For AI tools and agents</a></li>
          </ul>
        </div>
        <div>
          <h2>Legal</h2>
          <ul>
            <li><a href="/privacy.html">Privacy</a></li>
            <li><a href="/terms.html">Terms of use</a></li>
            <li><a href="/license.html">License</a></li>
            <li><a href="/security.html">Security</a></li>
            <li><a href="/code-signing-policy.html">Code signing policy</a></li>
          </ul>
        </div>
      </div>
      <div class="foot-bottom">
        <p>GPL-3.0 · built in the open on <a href="{REPO}">GitHub</a></p>
        <p>© {year} Ahmed Nefzaoui and contributors</p>
      </div>
      <p class="legal">Not affiliated with Tonec Inc.; Internet Download Manager and IDM are trademarks of their owner, named here only to compare.</p>
    </div>
  </footer>
  {stats_code()}"""


# In every head (templated pages get it through <!--@theme-->): the font, then the theme before
# the first paint.
THEME_SCRIPT = """<link rel="preload" href="/vendor/archivo/archivo-latin.woff2" as="font" type="font/woff2" crossorigin>
  <script>
    (function () {
      var d = document.documentElement;
      d.classList.remove('js-off');
      var q = /[?&]theme=(light|dark)/.exec(location.search);
      try {
        var t = q ? q[1] : localStorage.getItem('mdm-theme');
        if (t === 'light' || t === 'dark') d.setAttribute('data-theme', t);
        // The news banner (build.py announce_bar), once its close button hid this one.
        if (localStorage.getItem('mdm-ann') === '@ANN@') d.classList.add('ann-off');
      } catch (e) { if (q) d.setAttribute('data-theme', q[1]); }
    })();
  </script>"""


def head(path: str, title: str, desc: str, *, jsonld: list | None = None, og_type: str = "website",
         extra: str = "", noindex: bool = False) -> str:
    url = SITE + path
    ld = "".join(
        f'\n  <script type="application/ld+json">{json.dumps(x, ensure_ascii=False, separators=(",", ":"))}</script>'
        for x in (jsonld or [])
    )
    robots = '\n  <meta name="robots" content="noindex">' if noindex else ""
    return f"""<meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{esc(title)}</title>
  <meta name="description" content="{esc(desc)}">{robots}
  <meta name="theme-color" content="#1f63d6" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#0c1a33" media="(prefers-color-scheme: dark)">
  <meta name="color-scheme" content="light dark">
  <link rel="canonical" href="{url}">
  <meta property="og:type" content="{og_type}">
  <meta property="og:site_name" content="{NAME}">
  <meta property="og:title" content="{esc(title)}">
  <meta property="og:description" content="{esc(desc)}">
  <meta property="og:url" content="{url}">
  <meta property="og:image" content="{SITE}/assets/social.png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta property="og:image:alt" content="{NAME}: the download manager you already know, rebuilt to be faster">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48 64x64">
  <link rel="icon" href="/assets/favicon-32.png" type="image/png" sizes="32x32">
  <link rel="apple-touch-icon" href="/assets/apple-touch-icon.png">
  <link rel="manifest" href="/site.webmanifest">
  <link rel="alternate" type="application/atom+xml" title="{NAME} news" href="/news.xml">
  <link rel="stylesheet" href="/vitrine/vitrine.css">
  <link rel="stylesheet" href="/vitrine/vitrine-modal.css">
  <link rel="stylesheet" href="/styles.css">
  {THEME_SCRIPT.replace('@ANN@', announce_key())}
  <script src="/vitrine/vitrine-core.js" defer></script>
  <script src="/vitrine/vitrine-modal.js" defer></script>
  <script src="/vitrine/vitrine.js" defer></script>
  <script src="/main.js" defer></script>{ld}{extra}"""


def crumbs_ld(trail: list[tuple[str, str]]) -> dict:
    return {
        "@context": "https://schema.org", "@type": "BreadcrumbList",
        "itemListElement": [
            {"@type": "ListItem", "position": i + 1, "name": n, "item": SITE + p}
            for i, (n, p) in enumerate(trail)
        ],
    }


def crumbs_html(trail: list[tuple[str, str]]) -> str:
    items = []
    for i, (n, p) in enumerate(trail):
        last = i == len(trail) - 1
        items.append(f'<li aria-current="page">{esc(n)}</li>' if last else f'<li><a href="{p}">{esc(n)}</a></li>')
    return f'<ol class="crumbs" aria-label="Breadcrumb">{"".join(items)}</ol>'


def write(path: str, title: str, desc: str, body: str, *, section: str = "", jsonld: list | None = None,
          og_type: str = "website", priority: str = "0.6", noindex: bool = False, extra: str = "",
          src: list[str] | None = None) -> None:
    doc = f"""<!doctype html>
<html lang="en" class="js-off">
<head>
  {head(path, title, desc, jsonld=jsonld, og_type=og_type, noindex=noindex, extra=extra)}
</head>
<body>
  {header(section)}
  <main id="main">
{body}
  </main>
  {footer()}
</body>
</html>
"""
    target = OUT / (path.lstrip("/") + ("index.html" if path.endswith("/") else ""))
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(doc, "utf-8", newline="\n")
    if not noindex:
        PAGES.append((path, priority))
        if src:
            SOURCES[path] = src


def page_head(title: str, lede: str = "", trail: list[tuple[str, str]] | None = None, fine: str = "") -> str:
    c = crumbs_html(trail) if trail else ""
    l = f'\n        <p class="lede small">{lede}</p>' if lede else ""
    f = f'\n        <p class="fine">{fine}</p>' if fine else ""
    return f"""    <section class="page-head">
      <div class="wrap">
        {c}
        <h1>{title}</h1>{l}{f}
      </div>
    </section>"""


def page_tools(src: str, path: str, title: str) -> str:
    """Under an article written in the repository: edit its source, or report a problem with it."""
    q = urllib.parse.quote
    # The Website problem form (.github/ISSUE_TEMPLATE/website.yml), its page filled in.
    issue = f"{REPO}/issues/new?template=website.yml&title={q('Website: ' + title)}&page={q(SITE + path)}"
    return f"""<div class="page-tools">
          <a href="{REPO}/edit/main/{src}"><svg aria-hidden="true"><use href="#i-edit"/></svg>Edit this page on GitHub</a>
          <a href="{issue}"><svg aria-hidden="true"><use href="#i-issue"/></svg>Report a problem with this page</a>
          <a href="{REPO}/commits/main/{src}"><svg aria-hidden="true"><use href="#i-code"/></svg>Page history</a>
        </div>"""


def cta_band(text: str = "Free, open source, no ads, no trial.") -> str:
    return f"""<div class="cta-band"><p>{text}</p>
          <a class="btn btn-go" href="/download.html"><svg class="os-ico" aria-hidden="true"><use href="#os-windows"/></svg> Download {NAME}</a></div>"""


def waybill_fields() -> str:
    """The release's facts in the label's field grammar (the home page's waybill and the
    download page): what the visitor gets, for what, at what postage."""
    # The version and the size's figure are kept whole (translate="no"), so the sentence is the
    # same from one release to the next; the unit is translated ("MB", "МБ", "Mo") and the figure
    # written the page language's way (num(): "33,6" in German).
    figure, _, unit = SETUP_SIZE.partition(" ")
    size = f' <small>{num(float(figure), 1)} {unit}</small>' if SETUP_SIZE else ""
    return (f'<dl class="fields">'
            f'<div><dt>Postage</dt><dd>Free</dd></div>'
            f'<div><dt>Delivery</dt><dd><a href="/benchmark.html">1 GiB in 1.0 s</a> <small>IDM: 5.5 s</small> <small class="wb-note">local test server</small></dd></div>'
            f'<div><dt>System</dt><dd>Windows 10 and 11</dd></div>'
            f'<div><dt>Version</dt><dd><a href="/news.html" translate="no">{VERSION}</a>{size}</dd></div></dl>')


SOFTWARE_LD = {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    "name": NAME,
    "alternateName": "MDM",
    "description": "A free, open-source download manager laid out like Internet Download Manager (IDM), with torrents and video downloads built in.",
    "applicationCategory": "UtilitiesApplication",
    "applicationSubCategory": "Download manager",
    # The systems the latest release has files for: Windows 7 and Android from the release that
    # brings them (0.6.0), read from its files as the download page does.
    "operatingSystem": ", ".join(
        (["Windows 7"] if published("setup-win7-x64.exe") else [])
        + ["Windows 10", "Windows 11", "Linux", "macOS"]
        + (["Android"] if apk_out() else [])),
    "softwareVersion": VERSION,
    "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
    "license": "https://www.gnu.org/licenses/gpl-3.0.html",
    "url": SITE + "/",
    "downloadUrl": SITE + "/download.html",
    "installUrl": FILES["setup"],
    "screenshot": SITE + "/assets/screens/main-light.webp",
    "image": SITE + "/assets/logo-640.png",
    "author": {"@type": "Person", "name": "Ahmed Nefzaoui", "url": "https://github.com/anefzaoui"},
    "codeRepository": REPO,
    "featureList": [
        "Up to 128 connections per download with dynamic re-splitting",
        "Crash-safe resume", "HTTP, HTTPS, FTP and FTPS", "BitTorrent and magnet links",
        "Video downloads from web pages (yt-dlp)", "Browser extension for Chrome, Edge, Brave, Opera, Vivaldi and Firefox",
        "Queues and scheduler", "Speed limiter", "86 interface languages", "Portable mode",
        "Command line and automation API", "MCP server for AI assistants",
    ],
    "inLanguage": "en",
    "isAccessibleForFree": True,
}


# ---- Help: docs/*.md -------------------------------------------------------------------------

# Repository files that have a page here: links to them stay on the site.
ON_SITE = {
    "CONTRIBUTING.md": "/contributing.html",
    "SECURITY.md": "/security.html",
    "LICENSE": "/license.html",
    "CHANGELOG.md": "/news.html",
    "docs/bench/run5/REPORT.md": "/benchmark.html#report",
    "docs/bench": "/benchmark.html",
    "docs/automation-api.schema.json": "/automation-api.schema.json",
}


def doc_link(target: str, here: Path) -> str:
    """A link inside a docs page, made to work on the site."""
    if re.match(r"^[a-z]+:", target) or target.startswith("#"):
        return target
    path, _, frag = target.partition("#")
    frag = "#" + frag if frag else ""
    if path.endswith(".md") and "/" not in path and here.parent == ROOT / "docs":
        return ("/help/" if path == "README.md" else f"/help/{path[:-3]}.html") + frag
    if path.startswith("images/"):
        return f"/help/{path}"
    resolved = (here.parent / path).resolve()
    try:
        rel = resolved.relative_to(ROOT).as_posix()
    except ValueError:
        return target
    if rel in ON_SITE:
        return ON_SITE[rel] + frag
    if rel.startswith("docs/") and rel.endswith(".md") and rel.count("/") == 1:
        return doc_link(rel[5:], ROOT / "docs" / "x.md") + frag
    kind = "tree" if resolved.is_dir() else "blob"
    return f"{REPO}/{kind}/main/{rel}{frag}"


def doc_sections() -> list[tuple[str, list[tuple[str, str]]]]:
    """docs/README.md's sections and their pages: the help sidebar."""
    out: list[tuple[str, list[tuple[str, str]]]] = []
    for line in (ROOT / "docs" / "README.md").read_text("utf-8").splitlines():
        if line.startswith("## "):
            out.append((line[3:].strip(), []))
        elif out:
            m = re.match(r"- \*\*\[([^\]]+)\]\(([^)#]+\.md)\)\*\*", line)
            if m and m.group(2) not in [p for _, p in out[-1][1]]:
                out[-1][1].append((m.group(1), m.group(2)))
    return [(s, pages) for s, pages in out if pages]


def image_size(path: Path) -> tuple[int, int] | None:
    """A PNG's or WebP's width and height, read from its header (no imaging library)."""
    try:
        head = path.read_bytes()[:40]
    except OSError:
        return None
    if head[:8] == b"\x89PNG\r\n\x1a\n":
        return int.from_bytes(head[16:20], "big"), int.from_bytes(head[20:24], "big")
    if head[:4] == b"RIFF" and head[8:12] == b"WEBP":
        kind = head[12:16]
        if kind == b"VP8L":
            b = int.from_bytes(head[21:25], "little")
            return (b & 0x3FFF) + 1, ((b >> 14) & 0x3FFF) + 1
        if kind == b"VP8X":
            return int.from_bytes(head[24:27], "little") + 1, int.from_bytes(head[27:30], "little") + 1
        if kind == b"VP8 ":
            return int.from_bytes(head[26:28], "little") & 0x3FFF, int.from_bytes(head[28:30], "little") & 0x3FFF
    return None


def dark_of(name: str) -> str | None:
    """The night version of docs/images/<name>, when there is one: x-dark.webp beside x.webp
    (the help pictures, tools/shots/make.py), or main-dark.webp beside main-light.webp."""
    p = Path(name)
    stem = p.stem[: -len("-light")] if p.stem.endswith("-light") else p.stem
    dark = p.with_name(f"{stem}-dark{p.suffix}").as_posix()
    return dark if dark != name and (ROOT / "docs" / "images" / dark).is_file() else None


IMG = re.compile(r'<img\b([^>]*?)\s*/?>')


def shot_html(attrs: str, lazy: bool, link: bool = False) -> str:
    """A help picture as the page shows it: its real size (width and height, so nothing moves as
    it loads), lazy below the first one, and its night version beside it, the site's theme
    choosing which shows (.for-light / .for-dark, as on the home page: they follow the system's
    choice and the header's switch alike; a hidden lazy picture isn't fetched). A figure's picture
    (`link`) is a link to its file, so it opens big with no script as well; the lightbox (Vitrine,
    website/vitrine/) opens it over the page instead."""
    a = dict(re.findall(r'(\w[\w-]*)="([^"]*)"', attrs))
    src = a.get("src", "")
    m = re.match(r"/help/images/([\w./-]+)$", src)
    if not m:
        return f"<img{attrs}>"
    name = m.group(1)
    size = image_size(ROOT / "docs" / "images" / name)
    dims = f' width="{size[0]}" height="{size[1]}"' if size else ""
    alt = a.get("alt", "")
    load = ' loading="lazy" decoding="async"' if lazy else ' decoding="async"'
    dark = dark_of(name)

    def one(cls: str, url: str, d: str, ld: str) -> str:
        """One picture; in a link, the theme's class goes on the link."""
        own = f' class="{cls}"' if cls and not link else ""
        img = f'<img{own} src="{url}"{d} alt="{alt}"{ld}>'
        return f'<a class="{("shot-link " + cls).strip()}" href="{url}">{img}</a>' if link else img
    if not dark:
        return one("", src, dims, load)
    dsize = image_size(ROOT / "docs" / "images" / dark)
    ddims = f' width="{dsize[0]}" height="{dsize[1]}"' if dsize else dims
    return (one("for-light", src, dims, load)
            + one("for-dark", f"/help/images/{dark}", ddims, ' loading="lazy" decoding="async"'))


def help_figures(body: str) -> str:
    """docs/ pictures into figures. The Markdown stays plain for GitHub:

        ![What it shows](images/help/add-url.webp)
        *The caption.*

    is a figure with its caption (an image, then an italic line, in one paragraph); a picture
    alone in its paragraph is a figure without one. A numbered list after `<!-- steps -->` whose
    items are each a picture and its caption is a step strip: the pictures side by side, in
    order, each under its step; a bulleted list after `<!-- pictures -->`, pictures side by
    side without numbers. Every help picture gets its size, lazy loading after the first, and
    its night version."""
    seen = [0]

    def pic(attrs: str, link: bool = False) -> str:
        seen[0] += 1
        return shot_html(attrs, lazy=seen[0] > 1, link=link)

    def figure(inner: str, cls: str = "shot") -> str | None:
        m = re.fullmatch(r"\s*(?:<p>)?\s*<img\b([^>]*?)\s*/?>\s*(?:<br\s*/?>)?\s*(?:<em>((?:(?!</?p>).)*?)</em>)?\s*(?:</p>)?\s*", inner, re.S)
        if not m:
            return None
        cap = f"<figcaption>{m.group(2).strip()}</figcaption>" if m.group(2) else ""
        # A step reads what to do, then shows it.
        if cls == "step":
            return f'<figure class="{cls}">{cap}{pic(m.group(1), link=True)}</figure>'
        return f'<figure class="{cls}">{pic(m.group(1), link=True)}{cap}</figure>'

    def strip(m: re.Match) -> str:
        """A step strip (<!-- steps --> and a numbered list) or pictures side by side
        (<!-- pictures --> and a bulleted list)."""
        numbered = m.group(1) is not None
        items = re.findall(r"<li>(.*?)</li>", m.group(1) if numbered else m.group(2), re.S)
        figs = [figure(i, "step" if numbered else "shot") for i in items]
        if not items or None in figs:
            return re.sub(r"<!-- (steps|pictures) -->\s*", "", m.group(0))
        lis = "".join(f"<li>{f}</li>" for f in figs)
        tag, cls = ("ol", "steps") if numbered else ("ul", "pics")
        return f'<{tag} class="{cls} {cls}-{len(items)}">{lis}</{tag}>'

    # In page order, so the first picture is the one not loaded lazily.
    out = []
    pos = 0
    pat = re.compile(r"<!-- steps -->\s*<ol>(.*?)</ol>|<!-- pictures -->\s*<ul>(.*?)</ul>|<p>\s*<img\b[^>]*>\s*(?:<br\s*/?>)?\s*(?:<em>(?:(?!</?p>).)*?</em>)?\s*</p>|<img\b[^>]*>", re.S)
    for m in pat.finditer(body):
        out.append(body[pos:m.start()])
        text = m.group(0)
        if text.startswith("<!--"):
            out.append(strip(m))
        elif text.startswith("<p>"):
            out.append(figure(text) or text)
        else:
            out.append(pic(IMG.match(text).group(1)))
        pos = m.end()
    out.append(body[pos:])
    return "".join(out)


def on_this_page(body: str) -> str:
    """A help page's sections as links at its top, for a page with four or more: each one's
    heading id is its address (`/help/troubleshooting.html#cant-connect`), which a search engine
    can show as a "jump to" link under the page. The ids are GitHub's (github_slug), so a docs
    link works on GitHub and here alike; a heading that sets its own (`{#cant-connect}`) keeps
    it when its words change."""
    heads = re.findall(r'<h2 id="([^"]+)">(.*?)</h2>', body, re.S)
    if len(heads) < 4:
        return ""
    items = "".join(f'<li><a href="#{esc(i)}">{t.strip()}</a></li>' for i, t in heads)
    return f'<nav class="on-page" aria-label="On this page"><p>On this page</p><ol>{items}</ol></nav>'


# A question as people type it into a search box, the way the how-to guides' titles ask it
# (docs/how-to.md): "How do I ...?", "Why doesn't MDM ...?", "What does ... mean?". A heading
# that leans on the one before it ("Is the file damaged?", "Still not working?") isn't one.
SEARCH_QUESTION = re.compile(r"(?:How do I|Why (?:does|doesn't|can't)|What does)\b.*\?")


def section_text(part: str) -> str:
    """Part of a help page's HTML as one line of plain text, without its pictures and their
    captions (a figure's paragraph, a step strip's items) or comments. A table reads a row at a
    time, its cells joined by colons, without its header row."""
    part = re.sub(r"<!--.*?-->", "", part, flags=re.S)
    part = re.sub(r"<p>\s*<img\b.*?</p>", "", part, flags=re.S)
    part = re.sub(r"<li>\s*(?:<p>)?\s*<img\b.*?</li>", "", part, flags=re.S)
    part = re.sub(r"<thead>.*?</thead>", "", part, flags=re.S)

    def row(m: re.Match) -> str:
        line = ": ".join(c for c in (plain(x) for x in re.findall(r"<t[dh]\b[^>]*>(.*?)</t[dh]>", m.group(1), re.S)) if c)
        return f" {line}{'' if line[-1:] in '.?!' else '.'} " if line else " "

    part = re.sub(r"<tr>(.*?)</tr>", row, part, flags=re.S)
    return plain(part)


def guide_ld(heading: str, desc: str, path: str, body: str, first_para: str) -> list[dict]:
    """A help page's structured data besides its TechArticle, made from its own words (`body`,
    the page's HTML before help_figures):

    - HowTo, when the page is a procedure: its "Steps" list (a step for each item), or its
      numbered sections from 1 on ("## 1. Put the downloads in a queue": a step for each,
      named by its heading);
    - FAQPage, when its title is a question people search for (SEARCH_QUESTION), as the how-to
      guides' are: the title, answered by the first paragraph (the guide's short answer), and
      each later heading that is such a question, answered by its section."""
    out: list[dict] = []
    # [before the first heading, heading 1, section 1, heading 2, section 2, ...]
    parts = re.split(r'<h2 id="[^"]*">(.*?)</h2>', body, flags=re.S)
    sections = [(plain(parts[i]), parts[i + 1]) for i in range(1, len(parts) - 1, 2)]
    listed = re.search(r'<h2 id="steps">Steps</h2>\s*<ol>(.*?)</ol>', body, re.S)
    steps: list[dict] = []
    if listed:
        items = [t for t in (plain(x) for x in re.findall(r"<li>(.*?)</li>", listed.group(1), re.S)) if t]
        steps = [{"@type": "HowToStep", "position": i + 1, "text": t} for i, t in enumerate(items)]
    else:
        for h, part in sections:
            m = re.fullmatch(r"(\d+)\.\s+(.+)", h)
            if not m or int(m.group(1)) != len(steps) + 1:
                if steps:
                    break
                continue
            text = section_text(part)
            if text:
                steps.append({"@type": "HowToStep", "position": len(steps) + 1, "name": m.group(2),
                              "text": text})
        if len(steps) < 2:
            steps = []
    if steps:
        out.append({"@context": "https://schema.org", "@type": "HowTo", "name": heading,
                    "description": desc, "inLanguage": "en", "url": SITE + path, "step": steps})
    if SEARCH_QUESTION.fullmatch(heading):
        qa = [(heading, plain(md(first_para)))]
        qa += [(h, section_text(part)) for h, part in sections if SEARCH_QUESTION.fullmatch(h)]
        out.append({"@context": "https://schema.org", "@type": "FAQPage", "inLanguage": "en",
                    "url": SITE + path,
                    "mainEntity": [{"@type": "Question", "name": q,
                                    "acceptedAnswer": {"@type": "Answer", "text": a}}
                                   for q, a in qa if a]})
    return out


def build_help() -> None:
    sections = doc_sections()
    docs = sorted((ROOT / "docs").glob("*.md"))
    titles = {}
    for f in docs:
        first = f.read_text("utf-8").splitlines()[0]
        titles[f.name] = first.lstrip("# ").strip()
    used_images: set[str] = set()
    for f in docs:
        text = f.read_text("utf-8")
        text = re.sub(r"(?m)^\[← Back to docs index\]\(README\.md\)\s*\n", "", text)
        text = re.sub(r"(!?\[[^\]]*\])\(([^)\s]+)\)", lambda m: f"{m.group(1)}({doc_link(m.group(2), f)})", text)
        used_images.update(re.findall(r"/help/images/([\w./-]+)", text))
        lines = text.splitlines()
        h1 = lines[0].lstrip("# ").strip()
        rest = "\n".join(lines[1:])
        first_para = next((p for p in rest.split("\n\n") if p.strip() and not p.lstrip().startswith(("!", "#", "-", "|", ">"))), h1)
        is_index = f.name == "README.md"
        path = "/help/" if is_index else f"/help/{f.stem}.html"
        heading = "Help and tutorials" if is_index else re.sub(r"^Tutorial: (.)", lambda m: m.group(1).upper(), h1)
        title = (f"{NAME} help: user guide and tutorials" if is_index
                 else f"{heading} — {NAME} help")
        desc = clip(first_para)
        trail = [("Home", "/"), ("Help", "/help/")] + ([] if is_index else [(heading, path)])
        nav = ['<nav class="doc-nav" aria-label="Help pages">']
        for sec, pages in sections:
            nav.append(f"<p>{esc(sec)}</p>")
            for label, p in pages:
                href = f"/help/{p[:-3]}.html"
                cur = ' aria-current="page"' if p == f.name else ""
                nav.append(f'<a href="{href}"{cur}>{esc(label)}</a>')
        nav.append("</nav>")
        related = ""
        if not is_index:
            sib = next((pages for _, pages in sections if any(p == f.name for _, p in pages)), [])
            others = [(l, p) for l, p in sib if p != f.name][:5]
            if others:
                related = '<aside class="related"><h2>Related</h2><ul>' + "".join(
                    f'<li><a href="/help/{p[:-3]}.html">{esc(l)}</a></li>' for l, p in others) + "</ul></aside>"
        body = f"""{page_head(esc(heading), trail=trail)}
    <div class="wrap doc">
      {"".join(nav)}
      <article class="prose">
        {on_this_page(md(rest))}
        {help_figures(md(rest))}
        {related}
        {page_tools(f"docs/{f.name}", path, heading)}
        {cta_band()}
      </article>
    </div>"""
        md_path = "/help/index.md" if is_index else f"/help/{f.stem}.md"
        text_md = re.sub(r"\]\((/[^)\s]*)\)", lambda m: f"]({SITE}{m.group(1)})", f"# {heading}\n{rest}")
        (OUT / md_path.lstrip("/")).parent.mkdir(parents=True, exist_ok=True)
        (OUT / md_path.lstrip("/")).write_text(text_md.strip() + "\n", "utf-8", newline="\n")
        DOCS_MD.append((md_path, heading, desc, text_md))
        ld = [crumbs_ld(trail)]
        if not is_index:
            # Google's Article guidance: headline, the dates the source file was first and last
            # committed, the author with his page, the page's own pictures (else the site's card).
            first, last = git_dates().get(f"docs/{f.name}", ("", ""))
            pics = [SITE + "/help/images/" + n for n in re.findall(r'src="/help/images/([\w./-]+)"', md(rest))
                    if not n.endswith(".svg")][:3]
            ld.append({"@context": "https://schema.org", "@type": "TechArticle", "headline": heading,
                       "description": desc, "inLanguage": "en", "url": SITE + path,
                       **({"datePublished": first, "dateModified": last} if last else {}),
                       "image": pics or [SITE + "/assets/social.png"],
                       "about": {"@type": "SoftwareApplication", "name": NAME},
                       "author": {"@type": "Person", "name": "Ahmed Nefzaoui", "url": "https://github.com/anefzaoui"}})
            # A tutorial or how-to guide (docs/guide-*.md) is a HowTo too, and one whose title is
            # a question an FAQPage.
            ld += guide_ld(heading, desc, path, md(rest), first_para)
        # The how-to index and its guides light up Guides in the header; the rest, Help.
        guides = f.stem == "how-to" or f.stem.startswith("guide-")
        write(path, title, desc, body, section="guides" if guides else "help", jsonld=ld, og_type="article",
              src=[f"docs/{f.name}"],
              priority="0.7" if f.stem.startswith("guide-") or is_index else "0.6",
              extra=f'\n  <link rel="alternate" type="text/markdown" href="{md_path}">')
    dst = OUT / "help" / "images"
    used_images |= {d for d in map(dark_of, used_images) if d}
    for name in used_images:
        src = ROOT / "docs" / "images" / name
        if src.is_file():
            (dst / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst / name)


# ---- FAQ: website/content/faq.md ----------------------------------------------------------------

def slug(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-")


def build_faq() -> None:
    text = (CONTENT / "faq.md").read_text("utf-8").replace("{{REPO}}", REPO)
    groups: list[tuple[str, list[tuple[str, str, str]]]] = []  # (group, [(q, slug, answer md)])
    q = None
    for block in re.split(r"(?m)^(#{2,3} .+)$", text)[1:]:
        if block.startswith("## "):
            groups.append((block[3:].strip(), []))
        elif block.startswith("### "):
            m = re.match(r"### (.+?)(?:\s*\{#([\w-]+)\})?$", block.strip())
            q = (m.group(1).strip(), m.group(2) or slug(m.group(1)))
        elif q:
            groups[-1][1].append((q[0], q[1], block.strip()))
            q = None
    allq = [x for _, qs in groups for x in qs]
    FAQ_MD.extend((question, f"/faq/{s}.html", a) for question, s, a in allq)
    trail = [("Home", "/"), ("FAQ", "/faq/")]
    parts = []
    for g, qs in groups:
        parts.append(f'<h2 id="{slug(g)}">{esc(g)}</h2><ul class="faq-list">')
        # Each question keeps an id here too, so /faq/#is-it-free leads to it.
        parts += [f'<li id="{s}"><a href="/faq/{s}.html">{esc(question)}</a></li>' for question, s, _ in qs]
        parts.append("</ul>")
    ld = [crumbs_ld(trail), {
        "@context": "https://schema.org", "@type": "FAQPage",
        "mainEntity": [{"@type": "Question", "name": question,
                        "acceptedAnswer": {"@type": "Answer", "text": md(a)}} for question, _, a in allq],
    }]
    write("/faq/", f"Questions and answers — {NAME}",
          f"Answers about {NAME}: is it free, is it safe, how it compares with IDM, browsers, videos, torrents, speed, Mac and Linux, and more.",
          f"""{page_head("Questions and answers", "Short answers to what people ask most, each with a link to the full guide.", trail)}
    <div class="wrap narrow prose page-body">
      {"".join(parts)}
      {page_tools("website/content/faq.md", "/faq/", "Questions and answers")}
      {cta_band()}
    </div>""", section="faq", jsonld=ld, priority="0.8", src=["website/content/faq.md"])
    for gi, (g, qs) in enumerate(groups):
        for question, s, answer in qs:
            path = f"/faq/{s}.html"
            t = trail + [(question, path)]
            others = [x for x in qs if x[1] != s][:6]
            rel = '<aside class="related"><h2>More questions</h2><ul>' + "".join(
                f'<li><a href="/faq/{o[1]}.html">{esc(o[0])}</a></li>' for o in others) + "</ul></aside>"
            # FAQPage with its one question, not QAPage: Google keeps QAPage for pages where
            # people post answers, "not for FAQ pages" (structured-data/qapage).
            ld = [crumbs_ld(t), {"@context": "https://schema.org", "@type": "FAQPage", "url": SITE + path,
                                 "mainEntity": [{"@type": "Question", "name": question,
                                                 "acceptedAnswer": {"@type": "Answer", "text": plain(md(answer))}}]}]
            write(path, f"{question} — {NAME}", clip(md(answer)), f"""{page_head(esc(question), trail=t)}
    <div class="wrap narrow prose page-body">
      {md(answer)}
      {rel}
      {page_tools("website/content/faq.md", path, question)}
      {cta_band()}
    </div>""", section="faq", jsonld=ld, og_type="article", src=["website/content/faq.md"])


# ---- News: CHANGELOG.md -------------------------------------------------------------------------

def release_thanks(ver: str) -> str:
    """A release's closing thanks: everyone active on GitHub between the release before it and
    this one (tools/contributors.py window()), as round photos. Empty for a release GitHub doesn't
    list, or one nobody but the maintainer worked on."""
    if CREW is None or not CREW_RELEASES:
        return ""
    rel = next((r for r in CREW_RELEASES if contributors.vparts(r["version"]) == contributors.vparts(ver)), None)
    people = contributors.for_release(rel["tag"], CREW_RELEASES) if rel else None
    if not people:
        return ""
    before = [r["version"] for r in CREW_RELEASES if contributors.vparts(r["version"]) < contributors.vparts(ver)]
    since = (f'<p class="fine">Everyone who sent a pull request, opened an issue or commented on GitHub '
             f'since version <span translate="no">{esc(max(before, key=contributors.vparts))}</span>.</p>' if before else "")
    return f"""<div class="release-thanks">
          <h3>Thanks to</h3>
          {faces(people, 40)}
          {since}
        </div>"""


def build_news() -> None:
    text = (ROOT / "CHANGELOG.md").read_text("utf-8")
    releases = []
    for m in re.finditer(r"(?ms)^## \[([^\]]+)\](?: - (\d{4}-\d{2}-\d{2}))?\s*\n(.*?)(?=^## |\Z)", text):
        ver, date, body = m.group(1), m.group(2), m.group(3).strip()
        # Changes not released yet aren't news: a version past the published one comes with its
        # release (the release rebuilds the site).
        if ver.lower() == "unreleased" or (re.fullmatch(r"[\d.]+", ver) and vparts(ver) > vparts(VERSION)):
            continue
        body = re.sub(r"\]\((docs/[^)]+)\)", lambda x: "](" + doc_link(x.group(1).split("/", 1)[1], ROOT / "docs" / "x.md") + ")", body)
        # Every other link to a file of the repository (CONTRIBUTING.md, android/README.md...)
        # goes to its page here when it has one, else to the file on GitHub: the changelog's
        # relative links have no page of their own on the site.
        body = re.sub(r"\]\((?![a-z]+:|#|/)([^)\s]+)\)", lambda x: "](" + doc_link(x.group(1), ROOT / "CHANGELOG.md") + ")", body)
        releases.append((ver, date, body))
    trail = [("Home", "/"), ("News", "/news.html")]
    parts = []
    for ver, date, body in releases:
        when = f'<time datetime="{date}">{date}</time>' if date else '<time>Coming soon</time>'
        parts.append(f"""<section class="release" id="v{esc(ver)}">
        <h2>What's new in version {esc(ver)} {when}</h2>
        {md(body)}
        <p><a href="{REPO}/releases/tag/v{esc(ver)}">Release page and files on GitHub</a></p>
        {release_thanks(ver)}
      </section>""")
    write("/news.html", f"What's new — {NAME} version history",
          f"Every {NAME} release and what it changed, newest first: new features, fixes and downloads.",
          f"""{page_head("What's new", f"Every release and what it changed, newest first. Follow along with the <a href=\"/news.xml\">news feed</a> or watch the project on GitHub.", trail)}
    <div class="wrap narrow prose page-body">
      {"".join(parts)}
      {page_tools("CHANGELOG.md", "/news.html", "What's new")}
      {cta_band()}
    </div>""", section="news", jsonld=[crumbs_ld(trail)], priority="0.8", src=["CHANGELOG.md"])
    # Atom feed
    entries = []
    for ver, date, body in releases:
        updated = (date or TODAY) + "T00:00:00Z"
        entries.append(f"""  <entry>
    <title>{esc(NAME)} {esc(ver)}</title>
    <id>{SITE}/news.html#v{esc(ver)}</id>
    <link href="{SITE}/news.html#v{esc(ver)}"/>
    <updated>{updated}</updated>
    <content type="html">{esc(md(body))}</content>
  </entry>""")
    feed = f"""<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>{esc(NAME)} news</title>
  <id>{SITE}/news.xml</id>
  <link href="{SITE}/news.xml" rel="self"/>
  <link href="{SITE}/news.html"/>
  <updated>{TODAY}T00:00:00Z</updated>
  <author><name>Ahmed Nefzaoui</name></author>
{chr(10).join(entries)}
</feed>
"""
    (OUT / "news.xml").write_text(feed, "utf-8", newline="\n")


# ---- Contributors: tools/contributors.py ----------------------------------------------------------

# The badge after the maintainer's name: a 12-point rosette (r = 10.7 + 0.95 cos 12a), 24x24.
LEAD_BADGE = (
    "M12.0 0.4L12.7 0.7L13.4 1.4L14.0 2.2L14.5 2.6L15.2 2.5L16.1 2.1L17.0 1.8L17.8 1.9L18.3 2.5"
    "L18.5 3.5L18.6 4.5L18.9 5.1L19.5 5.4L20.5 5.5L21.5 5.7L22.1 6.2L22.2 7.0L21.9 7.9L21.5 8.8"
    "L21.4 9.5L21.8 10.0L22.6 10.6L23.3 11.3L23.6 12.0L23.3 12.7L22.6 13.4L21.8 14.0L21.4 14.5L"
    "21.5 15.2L21.9 16.1L22.2 17.0L22.1 17.8L21.5 18.3L20.5 18.5L19.5 18.6L18.9 18.9L18.6 19.5L"
    "18.5 20.5L18.3 21.5L17.8 22.1L17.0 22.2L16.1 21.9L15.2 21.5L14.5 21.4L14.0 21.8L13.4 22.6L"
    "12.7 23.3L12.0 23.6L11.3 23.3L10.6 22.6L10.0 21.8L9.5 21.4L8.8 21.5L7.9 21.9L7.0 22.2L6.2 "
    "22.1L5.7 21.5L5.5 20.5L5.4 19.5L5.1 18.9L4.5 18.6L3.5 18.5L2.5 18.3L1.9 17.8L1.8 17.0L2.1 "
    "16.1L2.5 15.2L2.6 14.5L2.2 14.0L1.4 13.4L0.7 12.7L0.4 12.0L0.7 11.3L1.4 10.6L2.2 10.0L2.6 "
    "9.5L2.5 8.8L2.1 7.9L1.8 7.0L1.9 6.2L2.5 5.7L3.5 5.5L4.5 5.4L5.1 5.1L5.4 4.5L5.5 3.5L5.7 2."
    "5L6.2 1.9L7.0 1.8L7.9 2.1L8.8 2.5L9.5 2.6L10.0 2.2L10.6 1.4L11.3 0.7Z"
)


# The maintainer's links' icons (Simple Icons, CC0; "website" a globe), 24x24 paths.
SOCIAL_ICONS = {
    "github": "M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12",
    "twitter": "M18.901 1.153h3.68l-8.04 9.19L24 22.846h-7.406l-5.8-7.584-6.638 7.584H.474l8.6-9.83L0 1.154h7.594l5.243 6.932ZM17.61 20.644h2.039L6.486 3.24H4.298Z",
    "linkedin": "M20.447 20.452h-3.554v-5.569c0-1.328-.027-3.037-1.852-3.037-1.853 0-2.136 1.445-2.136 2.939v5.667H9.351V9h3.414v1.561h.046c.477-.9 1.637-1.85 3.37-1.85 3.601 0 4.267 2.37 4.267 5.455v6.286zM5.337 7.433c-1.144 0-2.063-.926-2.063-2.065 0-1.138.92-2.063 2.063-2.063 1.14 0 2.064.925 2.064 2.063 0 1.139-.925 2.065-2.064 2.065zm1.782 13.019H3.555V9h3.564v11.452zM22.225 0H1.771C.792 0 0 .774 0 1.729v20.542C0 23.227.792 24 1.771 24h20.451C23.2 24 24 23.227 24 22.271V1.729C24 .774 23.2 0 22.222 0h.003z",
    "facebook": "M9.101 23.691v-7.98H6.627v-3.667h2.474v-1.58c0-4.085 1.848-5.978 5.858-5.978.401 0 .955.042 1.468.103a8.68 8.68 0 0 1 1.141.195v3.325a8.623 8.623 0 0 0-.653-.036 26.805 26.805 0 0 0-.733-.009c-.707 0-1.259.096-1.675.309a1.686 1.686 0 0 0-.679.622c-.258.42-.374.995-.374 1.752v1.297h3.919l-.386 2.103-.287 1.564h-3.246v8.245C19.396 23.238 24 18.179 24 12.044c0-6.627-5.373-12-12-12s-12 5.373-12 12c0 5.628 3.874 10.35 9.101 11.647Z",
    "website": "M12 0a12 12 0 1 0 0 24 12 12 0 0 0 0-24Zm7.9 7h-3.3a17 17 0 0 0-1.5-4.5A10 10 0 0 1 19.9 7ZM12 2c.9 1.3 1.6 3 2 5h-4c.4-2 1.1-3.7 2-5ZM2.3 14a10 10 0 0 1 0-4h3.4a19 19 0 0 0 0 4H2.3Zm.8 3h3.3c.4 1.7.9 3.2 1.5 4.5A10 10 0 0 1 3.1 17ZM6.4 7H3.1a10 10 0 0 1 4.8-4.5C7.3 3.8 6.8 5.3 6.4 7ZM12 22c-.9-1.3-1.6-3-2-5h4c-.4 2-1.1 3.7-2 5Zm2.3-7H9.7a17 17 0 0 1 0-4h4.6a17 17 0 0 1 0 4Zm.8 6.5c.6-1.3 1.1-2.8 1.5-4.5h3.3a10 10 0 0 1-4.8 4.5ZM18.3 14a19 19 0 0 0 0-4h3.4a10 10 0 0 1 0 4h-3.4Z",
}


def build_contributors() -> None:
    """/contributors.html: everyone the home page thanks, in their groups, with what they did."""
    path = "/contributors.html"
    trail = [("Home", "/"), ("Contributors", path)]
    groups = [("pr", "Pull requests"), ("issue", "Issues"), ("comment", "Comments")]
    words = {"prs": ("pull request", "pull requests"), "issues": ("issue", "issues"), "comments": ("comment", "comments")}
    sheets = []
    for key, name in groups:
        people = [p for p in CREW or [] if p["group"] == key]
        if not people:
            continue
        rows = []
        for p in people:
            counts = "".join(
                f'<li><b translate="no">{p[k]}</b> {w[0] if p[k] == 1 else w[1]}</li>'
                for k, w in words.items() if p[k])
            # The login in a block of its own marked translate="no": an inline one alone in its
            # block would still go to the translators (sitei18n unwraps a lone element).
            # The photo links there too, for the pointer only (the login is the link to tab to).
            rows.append(f'<li><a class="roster-pic" href="{esc(p["profile"])}" tabindex="-1" aria-hidden="true"><img src="{esc(contributors.avatar(p["avatar"], 96))}" '
                        f'width="48" height="48" alt="" loading="lazy" decoding="async"></a>'
                        f'<p class="roster-who" translate="no"><a href="{esc(p["profile"])}">{esc(p["login"])}</a></p>'
                        f'<ul class="roster-counts" role="list">{counts}</ul></li>')
        sheets.append(f"""<section class="sheet sheet-labelled roster-sheet" aria-labelledby="crew-{key}">
        <h2 class="sheet-band" id="crew-{key}"><b>{name}</b><span>{people_count(len(people))}</span></h2>
        <ul class="roster" role="list">{"".join(rows)}</ul>
      </section>""")
    # The maintainer first, alone and centred: the way people find his GitHub (the owner, 12-01).
    lead = LEAD or {"login": contributors.MAINTAINER, "name": "Ahmed Nefzaoui", "avatar": "",
                    "profile": f"https://github.com/{contributors.MAINTAINER}"}
    mine = f"{REPO}/{{}}?q=" + "+".join(["is%3A{}", f"author%3A{contributors.MAINTAINER}"])
    links = [("prs", "pull request", "pull requests", mine.format("pulls", "pr")),
             ("issues", "issue", "issues", mine.format("issues", "issue")),
             ("commits", "commit", "commits", f"{REPO}/commits?author={contributors.MAINTAINER}")]
    stats = "".join(
        f'<li><a href="{esc(url)}">'
        + (f'<b translate="no">{num(lead[k])}</b> {one if lead[k] == 1 else many}' if lead.get(k) else many.capitalize())
        + "</a></li>"
        for k, one, many, url in links)
    pic = (f'<a class="lead-pic" href="{esc(lead["profile"])}" tabindex="-1" aria-hidden="true"><img src="{esc(contributors.avatar(lead["avatar"], 224))}" '
           f'width="112" height="112" alt="" decoding="async"></a>' if lead["avatar"] else "")
    # His own words and links, as his GitHub profile has them (read at every build).
    bio = (f'<p class="lead-bio" translate="no">{esc(lead["bio"])}</p>' if lead.get("bio") else "")
    names = {"github": "GitHub", "twitter": "X", "linkedin": "LinkedIn", "facebook": "Facebook",
             "instagram": "Instagram", "youtube": "YouTube", "mastodon": "Mastodon", "bluesky": "Bluesky",
             "website": "Website"}
    social_links = [("github", lead["profile"])] + list(lead.get("social") or [])
    social = "".join(
        f'<li><a href="{esc(url)}" rel="me noopener" title="{names.get(kind, kind.capitalize())}">'
        f'<svg viewBox="0 0 24 24" aria-hidden="true"><path d="{SOCIAL_ICONS.get(kind, SOCIAL_ICONS["website"])}"/></svg>'
        f'<span class="sr-only">{esc(lead["name"])} on {names.get(kind, kind.capitalize())}</span></a></li>'
        for kind, url in social_links)
    social = f'<ul class="lead-social" role="list">{social}</ul>'
    person = {"@context": "https://schema.org", "@type": "Person", "name": lead["name"],
              "alternateName": lead["login"], "url": lead["profile"],
              "jobTitle": f"Creator and maintainer of {NAME}",
              "sameAs": [url for _, url in social_links]}
    if lead.get("avatar"):
        person["image"] = contributors.avatar(lead["avatar"], 460)
    if lead.get("bio"):
        person["description"] = lead["bio"]
    # The roster's own sheet, alone and centred above the lists.
    sheets.insert(0, f"""<section class="sheet sheet-labelled lead-sheet" aria-labelledby="crew-lead">
        <p class="sheet-band"><b>Maintainer</b><span>From the first line</span></p>
        <div class="lead">
          {pic}
          <h2 class="lead-name" id="crew-lead"><a href="{esc(lead["profile"])}" translate="no">{esc(lead["name"])}</a><svg class="lead-mark" viewBox="0 0 24 24" role="img" aria-label="Maintainer"><path d="{LEAD_BADGE}"/><path class="lead-tick" d="M7.6 12.2l3 3 5.8-6" fill="none" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg></h2>
          <p class="lead-headline">Creator and maintainer of {NAME}</p>
          {bio}
          <ul class="lead-stats" role="list">{stats}</ul>
          {social}
          <p class="lead-go"><a class="btn lead-btn" href="{esc(lead["profile"])}"><svg aria-hidden="true"><use href="#i-github"/></svg><span><span translate="no">@{esc(lead["login"])}</span> on GitHub</span></a></p>
        </div>
      </section>""")
    if CREW is None:
        sheets = sheets[:1]
        body = sheets[0] + f"""
      <div class="page-body prose">
        <p>The list couldn't be read from GitHub when this page was built. Everyone is on GitHub meanwhile, in the project's <a href="{REPO}/pulls?q=is%3Apr">pull requests</a> and <a href="{REPO}/issues?q=is%3Aissue">issues</a>.</p>
      </div>"""
    else:
        body = "\n      ".join(sheets)
    lede = ("Made possible by these amazing humans: everyone who sent a pull request, opened an issue or "
            "joined a conversation on GitHub. Thank you, every one of you.")
    fine = (f"From GitHub's public record, <time datetime=\"{TODAY}\" translate=\"no\">{TODAY}</time>: people with pull requests "
            "first, then those who opened issues, then those who commented, each once. The maintainer and "
            "automated accounts aren't counted.")
    write(path, f"Contributors — {NAME}",
          f"The people who made {NAME} possible: everyone who sent a pull request, opened an issue or joined a conversation on GitHub.",
          f"""{page_head("Contributors", lede, trail, fine)}
    <div class="wrap crew-page">
      {body}
      <p class="crew-join"><a class="btn btn-line" href="/contributing.html">Join them: the contributing guide</a></p>
    </div>""", jsonld=[crumbs_ld(trail), person], priority="0.5")


# ---- What others say: the stores' figures, quotes, /press.html ------------------------------------

TRENDSHIFT = "https://trendshift.io/repositories/337427"
SOURCEFORGE = "https://sourceforge.net/projects/mister-download-manager.mirror/files/"
RELEASE_KEY = f"{REPO}/blob/main/crates/tools/keys/mdm-release.asc"
# The figures the home page and /press.html show, read at every build and rounded down: the
# stores' from tallies.stores() (the Chrome Web Store listing; the add-ons API's
# average_daily_users and ratings), GitHub's from tallies.downloads() (the releases API, the
# download_count of every file of every release, as GitHub's own total and the README's badge). Trendshift's placements are with the
# awards (AWARDS). FIGURES_CHECKED: the day /press.html's links were last checked by hand.
FIGURES_CHECKED = "2026-11-18"


def downloads_figure() -> tuple[str, str, str, str] | None:
    if not DOWNLOADS.get("total"):
        return None
    return ("GitHub Releases", f"{REPO}/releases", f'{num(floor_figure(DOWNLOADS["total"]), plus=True)} downloads',
            "on GitHub, every version together")


def store_figure(key: str) -> tuple[str, str, str, str] | None:
    s = STORES.get(key)
    if not s:
        return None
    name, href, users = (("Chrome Web Store", CWS, "users") if key == "chrome"
                         else ("Firefox Add-ons", AMO, "daily users"))
    fine = (f'{num(round(s["rating"], 1), 1)} out of 5, from {ratings_count(s["ratings"])}' if s["ratings"]
            else "no ratings yet")
    return name, href, f'{num(floor_figure(s["users"]), plus=True)} {users}', fine


def figures() -> list[tuple[str, str, str, str]]:
    return [f for f in (store_figure("chrome"), store_figure("firefox"), downloads_figure()) if f]
# Where MDM comes from, for /press.html's "Available on": (name, link, what it is). The official
# places first; the community's packages are made by volunteers, each checked to install the
# release's own files (their checksums match SHA256SUMS.txt) when it was added.
OFFICIAL = [
    ("GitHub Releases", f"{REPO}/releases", "Every file of every version, with SHA256SUMS.txt and its signature"),
    ("misterdownloadmanager.com", "/download.html", "This website: its download links lead to GitHub Releases"),
    ("Chrome Web Store", CWS, "The browser extension, for Chrome, Edge, Brave, Opera and Vivaldi"),
    ("Firefox Add-ons", AMO, "The browser extension for Firefox"),
    ("WinGet", "/download.html#winget", "Windows' package manager installs the setup from GitHub Releases"),
    ("SourceForge mirror", SOURCEFORGE, "An automatic, exact copy of the GitHub releases; SourceForge shows ads around its downloads"),
]
COMMUNITY = [
    ("AUR: misterdownloadmanager-bin", "https://aur.archlinux.org/packages/misterdownloadmanager-bin", "Arch Linux, from the release's .tar.gz"),
    ("AUR: mister-download-manager-bin", "https://aur.archlinux.org/packages/mister-download-manager-bin", "Arch Linux, from the release's .deb"),
    ("Nix: misterdm-nix", "https://github.com/TamagoMasgend/misterdm-nix", "A Nix flake, for NixOS"),
    ("AM", "https://github.com/ivan-hc/AM", "A package manager for Linux AppImages: installs the release's AppImage"),
]
# The language groups of /press.html, in the reader's order: a quote's or a piece's `lang` (its
# first part) and the group's name.
PRESS_LANGS = {"en": "English", "ar": "Arabic", "bn": "Bengali", "zh": "Chinese", "fa": "Persian",
               "id": "Indonesian", "it": "Italian", "ko": "Korean", "pt": "Portuguese", "ru": "Russian",
               "tr": "Turkish"}


def content_tsv(name: str) -> list[list[str]]:
    """website/content/<name>'s rows (tab-separated; # lines are comments)."""
    return [l.split("\t") for l in (CONTENT / name).read_text("utf-8").splitlines()
            if l.strip() and not l.startswith("#")]


def figures_fields() -> str:
    """The stores' figures in the label's field grammar, each a link to where it was read. The
    sources' names are names (translate="no": a lone element in its block would still be sent)."""
    shown = figures()
    # --n: how many there are (a store's can be missing), so the desktop row is always full.
    return f'<dl class="fields figures" style="--n: {len(shown)}">' + "".join(
        f'<div><dt translate="no">{name}</dt><dd><a href="{esc(href)}">{value}</a><small>{fine}</small></dd></div>'
        for name, href, value, fine in shown) + "</dl>"


# Awards given to MDM, shown under the figures (home and /press.html). Only awards actually given:
# SourceForge's badge page shows its other badges greyed out until a project earns them; Trendshift's
# repository page lists the placements MDM reached ("achievements"), each the best it has had, and
# when it first did (read them again there before changing them). Each award:
#   giver, name: who gave it (a name, translate="no") and the award's name; `proper` when that name
#     is a name too (SourceForge's "Users Love Us"), so it isn't translated;
#   href: where it is shown; fine: its fine print (HTML), with the day it was seen or reached;
#   seal: the giver's own badge, light and dark, copied unchanged into website/assets/badges/
#     (SOURCES.txt says from where) and served from this site, so showing it asks no other site for
#     anything (the privacy page lists the only outside requests);
#   stamp: or, for a giver whose badge is a banner rather than a seal (Trendshift's), the rank as
#     the site's own ink stamp (the rank, the list it was on), never the giver's artwork.
SOURCEFORGE_PROJECT = "https://sourceforge.net/projects/mister-download-manager.mirror/"
AWARDS = [
    {"giver": "SourceForge", "name": "Users Love Us", "proper": True, "href": SOURCEFORGE_PROJECT,
     "seal": ("/assets/badges/sourceforge-users-love-us.svg", "/assets/badges/sourceforge-users-love-us-dark.svg"),
     "fine": 'Given by SourceForge, which keeps a copy of every release. '
             'Seen on <time datetime="2026-11-24" translate="no">2026-11-24</time>'},
    # trendshift.io/api/badge/trendshift/repositories/337427/{daily,weekly}[?language=Rust], checked
    # on 2026-11-27: #1 Rust repository of the day (first on 2026-11-09) and of the week (week 46 of
    # 2026); every language: #4 of the day (2026-11-09), #3 of the week (week 46). No monthly one.
    {"giver": "Trendshift", "name": "#1 Rust repository of the day and of the week", "href": TRENDSHIFT,
     "stamp": ("#1", "Rust"),
     "fine": 'All languages together: #3 repository of the week, #4 of the day. Reached on '
             '<time datetime="2026-11-09" translate="no">2026-11-09</time>, in week 46 of 2026'},
]


def awards_row() -> str:
    """AWARDS as a ruled row of seals: the badge (a day and a night version) or the rank's stamp,
    who gave it as the field name, the award's name as a link, its fine print. The seal repeats the
    name's link, so it is hidden from screen readers and the keyboard. Givers are names
    (translate="no"), and so are the awards' names that are names."""
    def seal(a: dict) -> str:
        if "seal" in a:
            light, dark = a["seal"]
            return (f'<img class="for-light-i" src="{light}" alt="" width="84" height="84" loading="lazy" decoding="async">'
                    f'<img class="for-dark-i" src="{dark}" alt="" width="84" height="84" loading="lazy" decoding="async">')
        rank, field = a["stamp"]
        return f'<span class="rank-stamp" translate="no"><b>{rank}</b><span>{field}</span></span>'

    def item(a: dict) -> str:
        keep = ' translate="no"' if a.get("proper") else ""
        return (f'<li class="award"><a class="award-seal" href="{esc(a["href"])}" tabindex="-1" aria-hidden="true">{seal(a)}</a>'
                f'<div class="award-text"><p class="field-name" translate="no">{a["giver"]}</p>'
                f'<p class="award-name"{keep}><a href="{esc(a["href"])}">{a["name"]}</a></p>'
                f'<p class="award-fine">{a["fine"]}</p></div></li>')
    items = "".join(item(a) for a in AWARDS)
    return f'<ul class="awards" role="list">{items}</ul>' if items else ""


def checked_on(text: str = "Checked on") -> str:
    return f'{text} <time datetime="{FIGURES_CHECKED}" translate="no">{FIGURES_CHECKED}</time>'


def figures_dates() -> str:
    """When the figures were read: the older of the stores' and GitHub's, each at the last build
    that could read it."""
    days = sorted(d for d in (stores_checked(), DOWNLOADS.get("checked", "")) if d)
    if not days:
        return checked_on("Figures checked on")
    return (f'Figures as of <time datetime="{days[0]}" '
            f'translate="no">{days[0]}</time>')


def said_list() -> str:
    """website/content/quotes.tsv: each quote as written, in its own language (all of them left to
    right), with its source; under it our translation, marked so (styles.css hides it where the
    page is in the quote's language). Who said it is a name: its block is translate="no"."""
    items = []
    for lang, language, who, role, outlet, date, url, quote, english in content_tsv("quotes.tsv"):
        when = f'<time datetime="{date}" translate="no">{date}</time>'
        source = f'<a href="{esc(url)}"><span translate="no">{esc(outlet)}</span></a>'
        if who == outlet:
            by, line = f'<b translate="no">{esc(who)}</b>', f"{role}, {when}"
        else:
            by, line = f'<b translate="no">{esc(who)}</b>', f"{role} on {source}, {when}"
            source = ""
        if source:
            by = f'<a href="{esc(url)}">{by}</a>'
        items.append(
            f'<li><figure class="said">'
            f'<blockquote lang="{lang}" dir="ltr" translate="no" cite="{esc(url)}"><p>{esc(quote)}</p></blockquote>'
            f'<div class="said-tr" data-same="{lang.split("-")[0]}"><p class="said-tr-name">Translated from {language}</p>'
            f'<p>{esc(english)}</p></div>'
            f'<figcaption><p class="said-by" translate="no">{by}</p><p class="said-where">{line}</p></figcaption>'
            f'</figure></li>')
    return f'<ul class="said-list" role="list">{"".join(items)}</ul>'


def signed_sheet() -> str:
    """The home page's proof of delivery: the stores' figures, then what people wrote."""
    return (f'<div class="sheet sheet-labelled signed-sheet"><p class="sheet-band"><b>Proof of delivery</b>'
            f'<span>{figures_dates()} · quotes exact, linked to their source</span></p>'
            f'{figures_fields()}{awards_row()}{said_list()}</div>')


# ---- Our own star ratings: the widget (website/rate.js) and its numbers ---------------------------

def ratings_on() -> bool:
    """Whether the site takes ratings: the Worker is deployed and the site knows its Turnstile key."""
    return bool(RATINGS_API and TURNSTILE_SITEKEY)


STAR_WORDS = ["Poor", "Fair", "Good", "Very good", "Excellent"]


def rate_sheet() -> str:
    """Visitors rate MDM from one to five stars (<!--@rate-->): the average, how many, how they
    rated (5 to 1, as bars) and the visitor's own pick, a radio group rate.js sends to the Worker
    with a Turnstile token; picking again changes the visitor's rating. The numbers are this
    build's (or the last known), so they show without scripts and match the structured data;
    rate.js reads them again when the sheet comes near. Nothing without the Worker (ratings_on)."""
    if not ratings_on():
        return ""
    r = RATINGS
    dist = r.get("distribution") or {}
    count = int(r.get("count") or 0)
    avg = float(r.get("average") or 0)
    top = max([int(dist.get(str(s), 0)) for s in range(1, 6)] + [1])
    star = '<svg class="rate-key-star" viewBox="0 0 24 24" aria-hidden="true"><use href="#i-star"/></svg>'
    bars = "".join(
        f'<li data-stars="{s}"><span class="rate-key" aria-hidden="true"><span translate="no">{s}</span>{star}</span>'
        f'<span class="sr-only">{s} {"star" if s == 1 else "stars"}:</span>'
        f'<span class="rate-bar" aria-hidden="true"><span class="rate-bar-fill" style="--share: {int(dist.get(str(s), 0)) / top:.4f}"></span></span>'
        f'<span class="rate-bar-n">{num(int(dist.get(str(s), 0)))}</span><span class="rate-you">Yours</span></li>'
        for s in range(5, 0, -1))
    picks = "".join(
        f'<label class="rate-star"><input type="radio" name="mdm-rating" value="{s}">'
        f'<svg viewBox="0 0 24 24" aria-hidden="true"><use href="#i-star"/></svg>'
        f'<span class="sr-only">{s} {"star" if s == 1 else "stars"}, {STAR_WORDS[s - 1].lower()}</span></label>'
        for s in range(1, 6))
    none = " hidden" if count else ""
    some = "" if count else " hidden"
    return f"""<section class="sheet sheet-labelled rate-sheet" id="rate" aria-labelledby="rate-title" data-rate data-api="{esc(RATINGS_API)}" data-sitekey="{esc(TURNSTILE_SITEKEY)}">
          <h3 class="sheet-band" id="rate-title"><b>Rate it yourself</b><span>Ratings given on this site, one per visitor</span></h3>
          <div class="rate-body">
            <div class="rate-score">
              <p class="field-name">Average</p>
              <div class="rate-score-in"{some} data-rate-some>
                <p class="rate-avg"><span data-rate-avg>{num(round(avg, 1), 1)}</span><span class="rate-of">out of 5</span></p>
                {stars(avg, "rate-stars-avg")}
                <p class="rate-count" data-rate-count>{ratings_count(count)}</p>
              </div>
              <p class="rate-none"{none} data-rate-none>No ratings yet. Yours can be the first.</p>
            </div>
            <div class="rate-dist">
              <p class="field-name" id="rate-dist-title">How people rated it</p>
              <ol class="rate-bars" role="list" aria-labelledby="rate-dist-title" data-rate-bars>{bars}</ol>
            </div>
            <fieldset class="rate-pick" data-rate-pick aria-describedby="rate-hint">
              <legend class="field-name">Your rating</legend>
              <p class="rate-noscript">Rating needs JavaScript. The numbers here are from this page's last update.</p>
              <div class="rate-stars" data-rate-stars>{picks}</div>
              <p class="rate-word" data-rate-word aria-hidden="true">From one star to five</p>
              <p class="rate-hint" id="rate-hint">One rating per visitor: pick again any time to change yours.</p>
              <button type="button" class="rate-remove" data-rate-remove hidden>Remove my rating</button>
              <p class="rate-status" data-rate-status role="status" aria-live="polite"></p>
              <div class="rate-check" data-rate-check></div>
              <p class="rate-stamp" aria-hidden="true">Thank you</p>
            </fieldset>
          </div>
        </section>
        <script src="/rate.js" defer></script>"""


def rating_ld() -> dict | None:
    """schema.org's AggregateRating for the SoftwareApplication: our own ratings only (never the
    stores': Google doesn't take ratings gathered on other sites), and only once there is one.
    The page that carries it shows the same numbers (rate_sheet)."""
    count = int(RATINGS.get("count") or 0)
    if not ratings_on() or count < 1:
        return None
    return {"@type": "AggregateRating", "ratingValue": round(float(RATINGS["average"]), 1),
            "ratingCount": count, "bestRating": 5, "worstRating": 1}


def press_groups(rows: list[list[str]]) -> str:
    """Pieces by language group (English first, then by name), each a link: its title in its own
    language, the outlet and the date. Titles and names stay as written (translate="no")."""
    order = sorted({r[1].split("-")[0] for r in rows},
                   key=lambda k: (k != "en", PRESS_LANGS[k]))
    out = []
    for key in order:
        items = "".join(
            f'<li><a href="{esc(url)}"><b lang="{lang}" dir="auto">{esc(title)}</b>'
            f'<span><span dir="auto">{esc(outlet)}</span> · <time datetime="{date}">{date}</time></span>'
            f'<svg class="mf-arrow" aria-hidden="true"><use href="#i-arrow"/></svg></a></li>'
            for _, lang, outlet, date, url, title in sorted(rows, key=lambda r: r[3], reverse=True)
            if lang.split("-")[0] == key)
        out.append(f'<div class="mf-group"><h3 class="mf-name">{PRESS_LANGS[key]}</h3>'
                   f'<ul class="mf-list press-list" role="list" translate="no">{items}</ul></div>')
    return "".join(out)


def channel_group(name: str, rows: list[tuple[str, str, str]], fine: str = "") -> str:
    items = "".join(
        f'<li><a href="{esc(href)}"><b translate="no">{esc(label)}</b><span>{what}</span>'
        f'<svg class="mf-arrow" aria-hidden="true"><use href="#i-arrow"/></svg></a></li>'
        for label, href, what in rows)
    note = f'<p class="fine channel-note">{fine}</p>' if fine else ""
    return (f'<div class="mf-group"><h3 class="mf-name">{name}</h3>'
            f'<div><ul class="mf-list" role="list">{items}</ul>{note}</div></div>')


def build_press() -> None:
    """/press.html: the stores' figures, what independent writers and video makers published about
    MDM (website/content/press.tsv), the fair criticism with our answer, and where MDM comes from."""
    path = "/press.html"
    trail = [("Home", "/"), ("Press and mentions", path)]
    rows = content_tsv("press.tsv")
    articles = [r for r in rows if r[0] == "article"]
    videos = [r for r in rows if r[0] == "video"]
    locker = "https://lockergnome.com/mister-download-manager-one-second-localhost-benchmark/"
    lede = ("What others wrote and filmed about Mister Download Manager, in their own languages, and the "
            "places to get it. Independent pieces only: pages that re-host MDM's files are left out.")
    fine = (f'{checked_on("Every link checked on")}. Wrote about MDM, or found a mistake here? '
            f'<a href="{REPO}/issues/new?template=website.yml&amp;page={urllib.parse.quote(SITE + path)}">Tell us on GitHub</a>.')
    body = f"""{page_head("Press and mentions", lede, trail, fine)}
    <div class="wrap press-page">
      <section class="sheet sheet-labelled press-sheet" aria-labelledby="figures-title">
        <h2 class="sheet-band" id="figures-title"><b>In figures</b><span>{figures_dates()}, rounded down</span></h2>
        {figures_fields()}
        {awards_row()}
      </section>
      <section class="sheet sheet-labelled press-sheet" aria-labelledby="articles-title">
        <h2 class="sheet-band" id="articles-title"><b>Articles and reviews</b><span>{len(articles)}, newest first in each language</span></h2>
        {press_groups(articles)}
      </section>
      <section class="sheet sheet-labelled press-sheet" aria-labelledby="videos-title">
        <h2 class="sheet-band" id="videos-title"><b>Videos</b><span>{len(videos)}, on YouTube</span></h2>
        {press_groups(videos)}
      </section>
      <section class="page-body prose press-critique" aria-labelledby="criticism">
        <h2 id="criticism">The fair criticism</h2>
        <p class="press-cite"><a href="{locker}"><cite lang="en" translate="no">Mister Download Manager's one-second gigabyte came from a server on the same PC</cite></a> <span>Chris Pirillo, <span translate="no">Lockergnome</span>, <time datetime="2026-11-12" translate="no">2026-11-12</time></span></p>
        <p>He is right about the setup. Our "1 GiB in 1 second" comes from a loopback test: both programs downloaded from a test server on the same PC. It compares the two programs under the same load; it doesn't measure an internet connection, and MDM won't make yours faster than it is. We now say so wherever the figure appears.</p>
        <p><a href="/benchmark.html">The benchmark report</a> has every run, the method and the raw data, so anyone can check it or run it again.</p>
      </section>
      <section class="sheet sheet-labelled press-sheet" id="available-on" aria-labelledby="available-title">
        <h2 class="sheet-band" id="available-title"><b>Available on</b><span>The official places first</span></h2>
        {channel_group("Official", OFFICIAL)}
        {channel_group("Community packages", COMMUNITY, "Made and kept up by volunteers, not by us. Each one installed the release's own files when we looked; check what yours installs against SHA256SUMS.txt.")}
      </section>
      <p class="crew-join"><a class="btn btn-line" href="/download.html#get-it-safely">How to get MDM safely</a></p>
    </div>"""
    write(path, f"Press and mentions — {NAME}",
          f"Articles, reviews and videos about {NAME} in many languages, its figures in the browser stores "
          "and on GitHub, and the official places to get it.",
          body, jsonld=[crumbs_ld(trail)], priority="0.5", src=["website/content/press.tsv"])


# ---- Languages: i18n/languages.tsv ---------------------------------------------------------------

def build_languages() -> None:
    rows = [l.split("\t") for l in (ROOT / "i18n" / "languages.tsv").read_text("utf-8").splitlines()
            if l and not l.startswith("#")]
    flags = ROOT / "crates" / "app" / "assets" / "flags"
    (OUT / "assets" / "flags").mkdir(parents=True, exist_ok=True)
    items = []
    for code, english, native, flag, *_ in sorted(rows, key=lambda r: r[1]):
        src = flags / f"{flag}.svg"
        img = ""
        if src.is_file():
            shutil.copy2(src, OUT / "assets" / "flags" / src.name)
            img = f'<img src="/assets/flags/{flag}.svg" width="24" height="18" alt="" loading="lazy">'
        tsv = f"{REPO}/blob/main/i18n/{code}.tsv"
        items.append(f'<li>{img}<span><a href="{tsv}" lang="{esc(code)}">{esc(native)}</a><small>{esc(english)}</small></span></li>')
    trail = [("Home", "/"), ("Languages", "/languages.html")]
    body = f"""{page_head(f"{NAME} in {len(rows)} languages", "Every display language Windows 11 offers, chosen by flag on the first start or any time in View → Language. Arabic, Hebrew, Persian, Urdu and Uyghur are laid out right to left.", trail)}
    <div class="wrap prose page-body" style="max-width:1180px">
      <h2>Every language</h2>
      <ul class="lang-grid" translate="no">{"".join(items)}</ul>
      <h2>Help translate</h2>
      <p>Most translations were made by machine and are waiting for a native speaker. If MDM speaks your language a little oddly, you can fix it in a few minutes, no programming needed:</p>
      <ol>
        <li>Click your language above: it opens its file on GitHub, one text per row.</li>
        <li>Correct the translation in the third column and delete the row's <code>#, machine</code> line.</li>
        <li>Propose the change with GitHub's pencil button. Your name goes into the release notes.</li>
      </ol>
      <p>The full guide is in the <a href="/contributing.html">contributing guide</a>, and <a href="/help/languages.html">Languages</a> in the help explains the picker and right-to-left layouts.</p>
      {cta_band()}
    </div>"""
    write("/languages.html", f"{NAME} in {len(rows)} languages — translations",
          f"{NAME} speaks {len(rows)} languages, every one Windows 11 offers, right to left included. See them all and help improve your own.",
          body, jsonld=[crumbs_ld(trail)], priority="0.6", src=["i18n/languages.tsv"])


# ---- Repository documents shown as pages --------------------------------------------------------

def build_repo_pages() -> None:
    """CONTRIBUTING.md as /contributing.html, its links kept working on the site."""
    f = ROOT / "CONTRIBUTING.md"
    text = f.read_text("utf-8")
    text = re.sub(r"(!?\[[^\]]*\])\(([^)\s]+)\)", lambda m: f"{m.group(1)}({doc_link(m.group(2), f)})", text)
    lines = text.splitlines()
    # The page's lede says what the file's first paragraph does.
    rest = "\n".join(lines[1:]).strip().split("\n\n", 1)[1]
    path = "/contributing.html"
    trail = [("Home", "/"), ("Contributing", path)]
    lede = ("Bug reports, ideas, translation fixes and pull requests are all welcome. "
            f'Everything happens in the open on <a href="{REPO}">GitHub</a>.')
    body = f"""{page_head("Contribute to Mister Download Manager", lede, trail)}
    <div class="wrap narrow prose page-body">
      <div class="contrib-ways">
        <a href="{REPO}/issues/new?template=bug.yml"><b>Report a bug</b><span>Something broken or odd? Tell us what you saw.</span></a>
        <a href="/languages.html"><b>Fix a translation</b><span>Five minutes on GitHub, no programming.</span></a>
        <a href="{REPO}/issues"><b>Pick an issue</b><span>See what's open and lend a hand.</span></a>
        <a href="{REPO}"><b>Star the project</b><span>It helps other people find it.</span></a>
      </div>
      {md(rest)}
      {page_tools("CONTRIBUTING.md", path, "Contributing")}
    </div>"""
    write(path, f"Contribute — {NAME}",
          "How to help Mister Download Manager: report bugs, fix translations, build it from source and send pull requests. The checks CI runs and the project's rules.",
          body, jsonld=[crumbs_ld(trail)], priority="0.5", src=["CONTRIBUTING.md"])


def bench_report() -> str:
    """docs/bench/run5/REPORT.md's table, for the benchmark page."""
    text = (ROOT / "docs" / "bench" / "run5" / "REPORT.md").read_text("utf-8")
    table = "\n".join(l for l in text.splitlines() if l.startswith("|"))
    env = next((l for l in text.splitlines()[1:] if l.strip()), "")
    return md(table) + f'<p class="fine">{esc(env)}</p>'


# ---- Pages written as Markdown (legal) -----------------------------------------------------------

def front(text: str) -> tuple[dict, str]:
    m = re.match(r"(?s)^---\n(.*?)\n---\n(.*)$", text)
    if not m:
        return {}, text
    meta = dict(l.split(": ", 1) for l in m.group(1).splitlines() if ": " in l)
    return meta, m.group(2)


def build_content_pages() -> None:
    for f in sorted(CONTENT.glob("*.md")):
        if f.name == "faq.md":
            continue
        raw = f.read_text("utf-8").replace("{{VERSION}}", VERSION).replace("{{REPO}}", REPO)
        meta, text = front(raw)
        # The day under the title as a date kept whole (translate="no"): the sentence around it
        # is then the same text every day, and its translations stay in use.
        meta = {k: v.replace("{{TODAY}}", f'<time datetime="{TODAY}" translate="no">{TODAY}</time>'
                             if k == "fine" else TODAY) for k, v in meta.items()}
        text = text.replace("{{TODAY}}", TODAY)
        if "{{THIRD_PARTY}}" in text:
            text = text.replace("{{THIRD_PARTY}}", third_party_table())
        path = f"/{f.stem}.html"
        trail = [("Home", "/"), (meta["title"], path)]
        html = md(text)
        if meta.get("compare"):
            html = pair_tables(html)
        body = f"""{page_head(esc(meta["title"]), meta.get("lede", ""), trail, meta.get("fine", ""))}
    <div class="wrap narrow prose page-body">
      {html}
      {page_tools(f"website/content/{f.name}", path, meta["title"])}
    </div>"""
        write(path, f'{meta["title"]} — {NAME}', meta["description"], body,
              jsonld=[crumbs_ld(trail)], priority=meta.get("priority", "0.3"), src=[f"website/content/{f.name}"])


def pair_tables(html: str) -> str:
    """A comparison page's tables (front matter `compare`), each row a field and two programs'
    values: the field's cell becomes the row's header, and each value is named by its column's
    heading (data-label), so a phone stacks the field over the two values side by side
    (styles.css, .side-pair)."""
    def one(m: re.Match) -> str:
        table = m.group(0)
        heads = [unescape(re.sub(r"<[^>]+>", "", h)).strip()
                 for h in re.findall(r"<th\b[^>]*>(.*?)</th>", table.split("</thead>")[0], flags=re.S)]
        def row(r: re.Match) -> str:
            cells = re.findall(r"<td\b([^>]*)>(.*?)</td>", r.group(1), flags=re.S)
            if not cells:
                return r.group(0)
            # A column's alignment (style="text-align: ...") stays on its cell.
            out = f'<th scope="row"{cells[0][0]}>{cells[0][1]}</th>' + "".join(
                f'<td{a} data-label="{esc(heads[i + 1]) if i + 1 < len(heads) else ""}">{c}</td>'
                for i, (a, c) in enumerate(cells[1:]))
            return f"<tr>{out}</tr>"
        head, _, rest = table.partition("</thead>")
        head = head.replace("<table>", '<table class="side-pair">', 1)
        return head + "</thead>" + re.sub(r"<tr>(.*?)</tr>", row, rest, flags=re.S)
    return re.sub(r"<table>.*?</table>", one, html, flags=re.S)


def third_party_table() -> str:
    rows = [l.split("\t") for l in (CONTENT / "third-party.tsv").read_text("utf-8").splitlines()
            if l and not l.startswith("#")]
    body = "".join(
        f'<tr><td>{f"<a href={chr(34)}{esc(r[3])}{chr(34)}>{esc(r[0])}</a>" if len(r) > 3 and r[3] else esc(r[0])}</td>'
        f"<td>{esc(r[1])}</td><td>{esc(r[2])}</td></tr>" for r in rows)
    return (f'<div class="table-wrap"><table class="crates" translate="no"><thead><tr><th>Library</th><th>Version</th>'
            f'<th>Licence</th></tr></thead><tbody>{body}</tbody></table></div>\n\n'
            f'{len(rows)} libraries.')


# ---- Hand-written pages: the home page, download, comparison, 404 --------------------------------

# The processors each system's downloads are built for, as far as the latest published release
# has their files: (row name, its id, the files as (link text, FILES key)).
PROCESSORS = {
    "windows": [
        ("Windows on ARM", "windows-arm64", [("setup-arm64.exe", "setup_arm64"),
                                             ("portable-arm64.zip", "portable_arm64"),
                                             ("arm64.zip", "zip_arm64")]),
        ("32-bit Windows", "windows-x86", [("setup-x86.exe", "setup_x86"),
                                           ("portable-x86.zip", "portable_x86"),
                                           ("x86.zip", "zip_x86")]),
        ("Windows 7 SP1, 64-bit", "windows-7-x64",
         [("setup-win7-x64.exe", "setup_win7_x64"), ("portable-win7-x64.zip", "portable_win7_x64"),
          ("win7-x64.zip", "zip_win7_x64")]),
        ("Windows 7 SP1, 32-bit", "windows-7-x86",
         [("setup-win7-x86.exe", "setup_win7_x86"), ("portable-win7-x86.zip", "portable_win7_x86"),
          ("win7-x86.zip", "zip_win7_x86")]),
    ],
    "linux": [
        ("ARM64", "linux-arm64", [(".AppImage", "appimage_arm64"), (".deb", "deb_arm64"),
                                  (".rpm", "rpm_arm64"), (".tar.gz", "tar_arm64")]),
    ],
}


def processor_out(file_key: str) -> bool:
    """Whether the latest published release has the file FILES[file_key] links to."""
    return published(FILES[file_key].rsplit(f"MisterDownloadManager-{VERSION}-", 1)[1])


def processor_rows(system: str) -> str:
    """The download page's rows for `system`'s other processors (<!--@processors windows-->):
    each one's files where the latest release has them; those still to come in one row with the
    "Coming with version" tag (none once that version is out without them)."""
    rows, coming = [], []
    for name, anchor, files in PROCESSORS[system]:
        if processor_out(files[0][1]):
            links = "&nbsp;· ".join(f'<a class="file" href="{FILES[key]}">{text}</a>' for text, key in files)
            rows.append(f'<div id="{anchor}"><dt>{name}</dt><dd>{links}</dd></div>')
        else:
            coming.append(name)
    tag = coming_banner("tag")
    if coming and tag:
        rows.append(f'<div><dt>{" · ".join(coming)}</dt><dd>{tag}</dd></div>')
    return "\n              ".join(rows)


def processor_names(system: str) -> str:
    """The processors `system`'s published downloads are for, as the cards and "What you need"
    say it: today's words ("64-bit", "x86-64") until the latest release has another's files."""
    if system == "windows":
        names = ["x64"] + [n for n, key in (("ARM64", "setup_arm64"), ("32-bit", "setup_x86"))
                           if processor_out(key)]
        if len(names) == 1:
            return "64-bit"
    else:
        names = ["x86-64"] + (["ARM64"] if processor_out("appimage_arm64") else [])
    return names[0] if len(names) == 1 else ", ".join(names[:-1]) + " and " + names[-1]


def fill(text: str) -> str:
    for k, v in FILES.items():
        text = text.replace("{{FILE_" + k.upper() + "}}", v)
    # Android words that read right before and after the APKs are out: <!--@apk-out ...--> is
    # said once they are, <!--@apk-soon ...--> until then.
    text = re.sub(r"<!--@apk-out (.*?)-->", lambda m: m.group(1) if apk_out() else "", text, flags=re.S)
    text = re.sub(r"<!--@apk-soon (.*?)-->", lambda m: "" if apk_out() else m.group(1), text, flags=re.S)
    for system in PROCESSORS:
        text = text.replace(f"<!--@processors {system}-->", processor_rows(system))
        text = text.replace("{{" + system.upper() + "_CPUS}}", processor_names(system))
    # What Windows 7 needs (<!--@windows7 ...-->): said once the latest release has its files.
    text = re.sub(r"<!--@windows7 (.*?)-->", lambda m: m.group(1) if processor_out("setup_win7_x64") else "",
                  text, flags=re.S)
    if "{{BENCH_REPORT}}" in text:
        text = text.replace("{{BENCH_REPORT}}", bench_report())
    for k in ("stars", "forks", "issues", "watchers"):
        text = text.replace("{{" + k.upper() + "}}", STATS.get(k, "–"))
    text = text.replace("<!--@star-->", star_band()).replace("<!--@editions-->", get_android())
    if "<!--@goals-->" in text:
        text = text.replace("<!--@goals-->", goals_section())
    text = text.replace("<!--@android-files-->", android_files()).replace("<!--@android-credits-->", android_credits())
    text = text.replace("{{PLAY_HREF}}", PLAY_HREF).replace("<!--@tallies-->", tallies_board())
    text = text.replace("<!--@editions-sheet-->", get_android("sheet"))
    text = text.replace("{{ANDROID_TAG}}", '<span class="tag stable">Stable</span>' if apk_out() else coming_banner("tag"))
    text = text.replace("{{STATS_API}}", esc(STATS_API))
    text = text.replace("<!--@split-->", split_button()).replace("<!--@gh-->", gh_pill("btn btn-ghost btn-big gh-big"))
    text = text.replace("<!--@stores-->", store_buttons()).replace("<!--@amo-->", store_pick("firefox"))
    text = text.replace("<!--@cws-->", store_pick("chrome")).replace("<!--@stores-asof-->", stores_asof())
    # Our own rating in the structured data only where the page shows it (rate_sheet).
    software_ld = dict(SOFTWARE_LD)
    # The author with his photo and every profile (sameAs), as /contributors.html has him.
    if LEAD:
        software_ld["author"] = {
            "@type": "Person", "name": LEAD["name"], "alternateName": LEAD["login"], "url": LEAD["profile"],
            "jobTitle": f"Creator and maintainer of {NAME}",
            "sameAs": [LEAD["profile"]] + [url for _, url in LEAD.get("social") or []],
            **({"image": contributors.avatar(LEAD["avatar"], 460)} if LEAD.get("avatar") else {}),
        }
    if "<!--@rate-->" in text and rating_ld():
        software_ld["aggregateRating"] = rating_ld()
    text = text.replace("<!--@rate-->", rate_sheet())
    text = text.replace("{{AMO}}", AMO).replace("{{CWS}}", CWS)
    if "<!--@features-->" in text:
        text = text.replace("<!--@features-->", manifest(feature_list()))
    text = coming_marks(text.replace("<!--@coming-->", coming_banner()))
    text = text.replace("<!--@crew-->", crew_pile()).replace("<!--@signed-->", signed_sheet())
    text = text.replace("<!--@fields-->", waybill_fields()).replace("<!--@barcode-->", barcode.svg(f"MDM {VERSION}"))
    return (text.replace("{{VERSION}}", VERSION).replace("{{REPO}}", REPO).replace("{{SITE}}", SITE)
            .replace("{{SPONSORS}}", SPONSORS).replace("{{RELEASE_KEY}}", RELEASE_KEY).replace("{{SOURCEFORGE}}", SOURCEFORGE).replace("{{SOFTWARE_LD}}", json.dumps(software_ld, ensure_ascii=False, separators=(",", ":"))))


def build_templated(name: str, path: str, section: str, priority: str) -> None:
    """website/<name>: a full page whose <!--@header--> and <!--@footer--> are filled in."""
    text = fill((WEB / name).read_text("utf-8"))
    text = text.replace("<!--@header-->", header(section)).replace("<!--@footer-->", footer())
    text = text.replace("<!--@theme-->", THEME_SCRIPT.replace("@ANN@", announce_key()))
    target = OUT / (path.lstrip("/") or "index.html")
    if path.endswith("/"):
        target = OUT / path.lstrip("/") / "index.html"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, "utf-8", newline="\n")
    if name != "404.html":
        PAGES.append((path, priority))
        SOURCES[path] = [f"website/{name}"]


# ---- Features: website/content/features/*.md, and the Themes page --------------------------------

FEATURES_DIR = CONTENT / "features"
# The features' groups, in the order the tiles and the index show them.
GROUPS = [("downloading", "Downloading"), ("organising", "Organising"), ("network", "Network"),
          ("app", "The app")]
# docs/images files the feature and theme pages show (copied to /help/images/ as the help's are).
FEATURE_IMAGES: set[str] = set()


def vparts(v: str) -> tuple:
    """A version's order (SemVer: "0.5" and "0.5.0" are the same version, 0.6.0-pre.1 comes
    before 0.6.0): tools/release/version.py's."""
    return mdm_version.sort_key(v or "0")


def upcoming() -> str:
    """UPCOMING while it is still to come: "" once it is unset or a release at or past it is out."""
    return UPCOMING if UPCOMING and vparts(VERSION) < vparts(UPCOMING) else ""


def is_coming(since: str) -> bool:
    """First in UPCOMING (or later): in the source, not in the download yet."""
    up = upcoming()
    return bool(up) and vparts(since) >= vparts(up)


def coming_banner(kind: str = "page") -> str:
    """The one "Coming with version 0.5" mark, wherever something isn't in the download yet: on
    a page ("page"), on a part of one ("section"), on a tile ("tag"). Empty once UPCOMING is out
    (see UPCOMING), so every one goes at once."""
    up = upcoming()
    if not up:
        return ""
    if kind == "tag":
        return f'<span class="coming coming-tag"><svg aria-hidden="true"><use href="#i-clock"/></svg>Coming with version {up}</span>'
    note = (f"It's in the source code now, not yet in the download (version {VERSION})." if kind == "page"
            else f"This part isn't in the download (version {VERSION}) yet.")
    return (f'<p class="coming coming-{kind}"><svg aria-hidden="true"><use href="#i-clock"/></svg>'
            f'<span><b>Coming with version {up}</b> <small>{note}</small></span></p>')


def coming_marks(text: str) -> str:
    """<!--@coming 0.5--> in a page: the section's banner while that version is to come."""
    return re.sub(r"(?:<p>\s*)?<!--@coming ([\d.]+)-->(?:\s*</p>)?",
                  lambda m: coming_banner("section") if is_coming(m.group(1)) else "", text)


def feature_list() -> list[dict]:
    """Every feature file's front matter (and its body), by group, then `order`."""
    out = []
    for f in sorted(FEATURES_DIR.glob("*.md")):
        meta, body = front(f.read_text("utf-8"))
        meta = {k.strip(): v.strip() for k, v in meta.items()}
        for key in ("name", "line", "group", "order", "since"):
            if not meta.get(key):
                sys.exit(f"{f.relative_to(ROOT)}: no {key}")
        if meta["group"] not in dict(GROUPS):
            sys.exit(f"{f.relative_to(ROOT)}: group {meta['group']!r} isn't one of {[g for g, _ in GROUPS]}")
        meta.update(slug=f.stem, body=body, file=f, href=meta.get("href") or f"/features/{f.stem}.html")
        out.append(meta)
    rank = {g: i for i, (g, _) in enumerate(GROUPS)}
    return sorted(out, key=lambda m: (rank[m["group"]], int(m["order"])))


def picture(src: str, alt: str, lazy: bool = False) -> str:
    """A screenshot and its night version, the site's theme choosing which shows: `images/...`
    (docs/images, as the help pages have them) or `/assets/screens/<x>-light.webp` (the home
    page's)."""
    load = ' loading="lazy" decoding="async"' if lazy else ' decoding="async"'
    if src.startswith("/assets/"):
        dark = src.replace("-light.", "-dark.")
        size = image_size(WEB / src.lstrip("/"))
        dsize = image_size(WEB / dark.lstrip("/")) if dark != src else None
        url, durl = src, dark
    else:
        name = src.removeprefix("images/")
        size = image_size(ROOT / "docs" / "images" / name)
        d = dark_of(name)
        dsize = image_size(ROOT / "docs" / "images" / d) if d else None
        url, durl = f"/help/images/{name}", f"/help/images/{d}"
        FEATURE_IMAGES.update({name} | ({d} if d else set()))
    if not size:
        sys.exit(f"picture {src}: no such picture")
    dims = f' width="{size[0]}" height="{size[1]}"'
    if not dsize:
        return f'<img src="{url}"{dims} alt="{esc(alt)}"{load}>'
    return (f'<img class="for-light" src="{url}"{dims} alt="{esc(alt)}"{load}>'
            f'<img class="for-dark" src="{durl}" width="{dsize[0]}" height="{dsize[1]}" alt="{esc(alt)}" loading="lazy" decoding="async">')


def manifest(feats: list[dict], heading: str = "h3") -> str:
    """Every feature in one ruled packing list, by group, each a link to its page: the home
    page's contents and /features/."""
    rows = []
    for g, label in GROUPS:
        items = "".join(
            f'<li><a href="{m["href"]}"><b>{esc(m["name"])}</b><span>{esc(m["line"])}</span>'
            f'{coming_banner("tag") if is_coming(m["since"]) else ""}'
            f'<svg class="mf-arrow" aria-hidden="true"><use href="#i-arrow"/></svg></a></li>'
            for m in feats if m["group"] == g)
        rows.append(f'<div class="mf-group"><{heading} class="mf-name">{label}</{heading}>'
                    f'<ul class="mf-list" role="list">{items}</ul></div>')
    soon = sum(is_coming(m["since"]) for m in feats)
    fine = f"{len(feats)} features, every one free" + (f" · {soon} coming with version {upcoming()}" if soon else "")
    return (f'<div class="sheet sheet-labelled manifest"><p class="sheet-band"><b>Contents</b>'
            f'<span>{fine}</span></p>{"".join(rows)}</div>')


def site_md(text: str) -> str:
    """A feature page's Markdown, written as docs/ pages are (their links and pictures), as HTML."""
    here = ROOT / "docs" / "x.md"
    text = re.sub(r"(!?\[[^\]]*\])\(([^)\s]+)\)", lambda m: f"{m.group(1)}({doc_link(m.group(2), here)})", text)
    used = set(re.findall(r"/help/images/([\w./-]+)", text))
    FEATURE_IMAGES.update(used | {d for d in map(dark_of, used) if d})
    return coming_marks(help_figures(md(text)))


def help_href(ref: str) -> str:
    page, _, frag = ref.partition("#")
    return doc_link(page, ROOT / "docs" / "x.md") + (f"#{frag}" if frag else "")


def feature_label(m: dict) -> str:
    """A feature's facts in the waybill's field grammar, stuck on its picture."""
    if is_coming(m["since"]):
        since = f'<dd>Version {esc(upcoming())} <small>coming</small></dd>'
    else:
        # The news page's ids are full versions (v0.5.0): a `since` of 0.5 is its first release.
        full = m["since"] + ".0" * (2 - m["since"].count("."))
        since = f'<dd><a href="/news.html#v{esc(full)}">Version {esc(m["since"])}</a> <small>and later</small></dd>'
    rows = []
    if m.get("where"):
        where = re.sub(r"`([^`]+)`", r'<code translate="no">\1</code>', esc(m["where"]))
        rows.append(f'<div class="wide"><dt>In the app</dt><dd>{where}</dd></div>')
    rows.append(f"<div><dt>Since</dt>{since}</div>")
    rows.append('<div class="pair"><dt>Postage</dt><dd>Free</dd></div>')
    if m.get("help"):
        rows.append(f'<div class="wide"><dt>Full guide</dt><dd><a href="{help_href(m["help"])}">Step by step in the help</a></dd></div>')
    return (f'<aside class="waybill feature-label" aria-label="At a glance"><div class="wb-band">'
            f'<img src="/assets/logo-64.png" width="32" height="32" alt=""><span class="wb-from"><b>{esc(m["name"])}</b>'
            f'<small>Mister Download Manager</small></span></div><dl class="fields">{"".join(rows)}</dl></aside>')


def build_features() -> None:
    feats = feature_list()
    index_trail = [("Home", "/"), ("Features", "/features/")]
    for m in feats:
        if m["href"] != f"/features/{m['slug']}.html":
            continue  # a feature with a page of its own elsewhere (Themes)
        for key in ("title", "headline", "lede", "description"):
            if not m.get(key):
                sys.exit(f"{m['file'].relative_to(ROOT)}: no {key}")
        path = m["href"]
        trail = index_trail + [(m["name"], path)]
        shot = (f'<figure class="feature-shot" data-lightbox>{picture(m["shot"], m.get("shot_alt") or m["name"])}</figure>'
                if m.get("shot") else "")
        others = [x for x in feats if x["group"] == m["group"] and x is not m]
        more = "".join(f'<li><a href="{x["href"]}">{esc(x["name"])}</a></li>' for x in others)
        group = dict(GROUPS)[m["group"]]
        body = f"""{page_head(esc(m["headline"]), esc(m["lede"]), trail)}
    <div class="wrap feature-top">
      {coming_banner() if is_coming(m["since"]) else ""}
      <div class="feature-parcel{"" if shot else " no-shot"}">{shot}{feature_label(m)}</div>
    </div>
    <div class="wrap narrow page-body prose feature-body">
      {site_md(slot_figures(m["body"]))}
      <aside class="related more-features"><h2>More in {esc(group)}</h2><ul>{more}<li><a href="/features/">Every feature</a></li></ul></aside>
      {page_tools(f"website/content/features/{m['slug']}.md", path, m["name"])}
      {cta_band()}
    </div>"""
        ld = [crumbs_ld(trail), {"@context": "https://schema.org", "@type": "WebPage", "name": m["title"],
                                 "description": m["description"], "inLanguage": "en",
                                 "about": {"@type": "SoftwareApplication", "name": NAME}}]
        write(path, f'{m["title"]} — {NAME}', m["description"], body, section="features", jsonld=ld, priority="0.7",
              src=[m["file"].relative_to(ROOT).as_posix()])
    body = f"""{page_head("Everything it does", "Every feature has a page of its own: what it does, where it is in the app, and the real window. All of it is free, in every copy.", index_trail, WHATS_NEW_LINK)}
    <div class="wrap features-index">
      {manifest(feats, "h2")}
    </div>"""
    write("/features/", f"Features — {NAME}",
          f"Every feature of {NAME}: acceleration and resume, the browser extension, video, torrents, the scheduler, the link grabber, themes and more.",
          body, section="features", jsonld=[crumbs_ld(index_trail)], priority="0.8",
          src=[m["file"].relative_to(ROOT).as_posix() for m in feats])


# ---- Themes: website/content/themes.toml, and the theme file format from the app's own code -----

THEME_SAMPLE = '''name = "Harbour"
inherits = "classic"
icons = "color"

[seeds.light]
background = "#eef3f6"
surface = "#ffffff"
text = "#11202b"
accent = "#0f6c8c"

[seeds.dark]
background = "#14212a"
surface = "#0e171d"
text = "#e8f0f4"
accent = "#5cc3e6"

[sizes]
radius = 6

[controls]
focus = "ring"'''


def theme_keys() -> dict[str, list[tuple[str, str]]]:
    """The keys a theme file can set, read from crates/app/src/palette.rs (the colour roles and
    the sizes with their descriptions, the control styles), so the page never drifts from what
    the app reads (themefile.rs)."""
    src = (ROOT / "crates" / "app" / "src" / "palette.rs").read_text("utf-8")
    keys = re.findall(r'(?m)^\s+[a-z_0-9]+: "([a-z0-9.-]+)", "([^"]+)" =', src)
    sizes = [k for k in keys if k[0] in ("border", "focus-line") or k[0].startswith(("radius", "chevron.width", "font.", "list.row", "list.header", "tooltip."))]
    colors = [k for k in keys if k not in sizes]
    styles: dict[str, list[str]] = {}
    for k, v in re.findall(r'\("([a-z-]+)", "([a-z-]+)"\) =>', src):
        styles.setdefault(k, []).append(v)
    if len(colors) < 50 or len(sizes) < 5 or len(styles) < 4:
        sys.exit("crates/app/src/palette.rs: the theme keys couldn't be read (build.py theme_keys)")
    return {"colors": colors, "sizes": sizes, "controls": [(k, ", ".join(v)) for k, v in styles.items()]}


def keys_table(rows: list[tuple[str, str]], head: str) -> str:
    body = "".join(f'<tr><td><code translate="no">{esc(k)}</code></td><td>{esc(d)}</td></tr>' for k, d in rows)
    return f'<div class="table-wrap"><table class="keys"><thead><tr><th>Key</th><th>{head}</th></tr></thead><tbody>{body}</tbody></table></div>'


def build_themes() -> None:
    import tomllib
    data = tomllib.loads((CONTENT / "themes.toml").read_text("utf-8"))
    themes = data["theme"]
    keys = theme_keys()
    since = next(m["since"] for m in feature_list() if m["href"] == "/themes.html")
    tiles = []
    for i, th in enumerate(themes):
        tag = coming_banner("tag") if th.get("tag") and is_coming(since) else ""
        note = f'<p class="theme-note">{esc(th["note"])}</p>' if th.get("note") else ""
        tiles.append(f"""<li class="theme-tile">
          <figure class="theme-shot" data-lightbox>{picture(th["shot"], f"The main window in the {th['name']} theme", lazy=i > 3)}{note}</figure>
          <div class="theme-text"><h3>{esc(th["name"])}</h3><p>{esc(th["feel"])}</p>{tag}</div>
        </li>""")
    tiles.append("""<li class="theme-tile theme-own"><a href="#make-your-own">
          <span class="theme-plus"><svg aria-hidden="true"><use href="#i-plus"/></svg></span>
          <span class="theme-text"><b>Make your own theme</b><span>A text file of colours and sizes, tried in seconds. Three steps.</span></span></a></li>""")
    prompt = (CONTENT / "theme-prompt.txt").read_text("utf-8").strip()
    builtin = ", ".join(f"<code>{esc(t['id'])}</code>" for t in themes if t["id"] != "native"
                        and (ROOT / "crates" / "app" / "assets" / "themes" / f"{t['id']}.toml").is_file())
    trail = [("Home", "/"), ("Themes", "/themes.html")]
    themes_dir = f"{REPO}/tree/main/crates/app/assets/themes"
    body = f"""{page_head("The same window, your way", "View → Theme changes how MDM looks at once and keeps everything where it was. Pick one of the built-in looks, each with a light and a dark side, or make your own in a text file.", trail)}
    <div class="wrap themes">
      {coming_banner()}
      <div class="themes-bar">
        <p>{len(themes)} built-in themes · light and dark</p>
        <div class="variant-seg" role="group" aria-label="Show the themes" data-variant-switch hidden>
          <button type="button" aria-pressed="true" data-variant="light">Light</button><button type="button" aria-pressed="false" data-variant="dark">Dark</button>
        </div>
      </div>
      <ul class="theme-grid" role="list" data-variant-grid>
        {"".join(tiles)}
      </ul>
    </div>
    <div class="wrap narrow page-body prose make-own" id="make-your-own">
      <h2>Make your own theme</h2>
      <p>A theme is one small text file, in <a href="https://toml.io/">TOML</a> (or JSON). It names only what it changes; everything else comes from the theme it builds on. You don't need to build MDM or know how to program.</p>
      <ol class="make-steps">
        <li id="make-it"><h3>Make it</h3>
          <p>Start with a few colours, then add more as you go:</p>
          <pre><code translate="no">{esc(THEME_SAMPLE)}</code></pre>
          <ul>
            <li><code>inherits</code> is the theme yours starts from: <code>classic</code> (the default), {builtin}, or another theme file in the same folder.</li>
            <li><code>[seeds]</code> are a handful of colours (<code>background</code>, <code>surface</code>, <code>header</code>, <code>text</code>, <code>accent</code>, <code>selection</code>, <code>error</code>, <code>warning</code>, <code>success</code>) that MDM spreads over every control. <code>[seeds.light]</code> and <code>[seeds.dark]</code> give each side its own.</li>
            <li><code>[colors]</code> sets single colour roles on both sides, <code>[light]</code> and <code>[dark]</code> on one side only: <code>#rrggbb</code>, or <code>#rrggbbaa</code> with transparency.</li>
            <li><code>[sizes]</code> are corner radii, border widths, font sizes and row heights, in pixels. <code>[controls]</code> chooses the shape of text boxes, check boxes, buttons, progress bars, scroll bars, column headers, the focus mark and the title bar, and the menus' font.</li>
            <li><code>icons</code> is <code>color</code>, <code>mono</code> or <code>accent</code>. A theme in a folder of its own (<code>my-theme/theme.toml</code>) can bring its icons in <code>icons/16</code> and <code>icons/24</code>, each named for what it shows (<code>tb-add-url.svg</code>, <code>cat-music.png</code>); <code>-symbolic</code> ones take the theme's text colour.</li>
            <li><code>contrast = "high"</code> strengthens every edge and text colour on top.</li>
          </ul>
          <p>A key MDM doesn't know, or a value it can't read, is skipped and written to MDM's log (the <code>logs</code> folder beside the themes folder), so a file made for a newer MDM still loads. The built-in themes are written the same way: <a href="{themes_dir}">read them on GitHub</a>.</p>
          <details class="keys-ref"><summary>Every colour role ({len(keys["colors"])})</summary>{keys_table(keys["colors"], "What it colours")}</details>
          <details class="keys-ref"><summary>Every size ({len(keys["sizes"])})</summary>{keys_table(keys["sizes"], "What it sets")}</details>
          <details class="keys-ref"><summary>Every control style ({len(keys["controls"])})</summary>{keys_table(keys["controls"], "Its styles")}</details>
          <h4 id="ai-prompt">Or let an AI assistant write it</h4>
          <p>Copy this prompt into your AI assistant and describe the look you want at its end. It gives the assistant the format, the keys and the rules: readable text and a visible focus in both sides, and nothing copied from anyone else's artwork. Look at both sides yourself before you share the result.</p>
          <div class="prompt-box">
            <button class="btn btn-line copy-btn" type="button" data-copy="theme-prompt" hidden><svg class="os-ico" aria-hidden="true"><use href="#i-copy"/></svg><span data-copy-label>Copy the prompt</span></button>
            <pre id="theme-prompt"><code translate="no">{esc(prompt)}</code></pre>
          </div>
        </li>
        <li id="try-it"><h3>Try it, without building MDM</h3>
          <p>Put the file in MDM's themes folder. <b>View → Theme → Open themes folder</b> opens it, and makes it the first time. It is in MDM's data folder:</p>
          <dl class="fields os-paths">
            <div><dt>Windows</dt><dd><code translate="no">%APPDATA%\\misterdownloadmanager\\themes</code></dd></div>
            <div><dt>Linux</dt><dd><code translate="no">~/.local/share/misterdownloadmanager/themes</code></dd></div>
            <div><dt>macOS</dt><dd><code translate="no">~/Library/Application Support/misterdownloadmanager/themes</code></dd></div>
            <div><dt>Portable copy</dt><dd><code translate="no">data\\themes</code> beside the program</dd></div>
          </dl>
          <p>Within two seconds it shows in <b>View → Theme</b>, under the built-in themes, by the <code>name</code> it gives itself. Pick it and the whole window changes at once. After you edit the file, pick it again in <b>View → Theme</b> to see the change. <b>View → Dark Mode support</b> and <b>Always dark</b> switch between its light and dark side.</p>
          <p><b>View → Theme → Add a theme file…</b> does it for you: pick the file anywhere, and MDM copies it into the themes folder and uses it at once.</p>
          <h4 id="schemes">Already have a Base16 or pywal scheme?</h4>
          <p>It's a theme already. A <a href="https://github.com/tinted-theming/schemes">Base16 or Base24 scheme</a> (<code>.yaml</code>) or pywal's <code>colors.json</code>, added the same way, changes MDM's colours and nothing else: the scheme's backgrounds behind the list and the windows, its text kept readable (4.5:1 or more), its blue on the focus, the selection and the progress bar. Once <code>wal</code> has run, <b>View → Theme</b> lists <b>pywal</b>, read from <code>~/.cache/wal/colors.json</code> (<code translate="no">%USERPROFILE%\\.cache\\wal\\colors.json</code> on Windows), and MDM follows each new wallpaper's colours within two seconds. <a href="{REPO}/blob/main/docs/themes.md#base16-and-pywal-colour-schemes">The guide</a> shows which colour goes where.</p>
        </li>
        <li id="share-it"><h3>Share it</h3>
          <p>Made something others would like? Open a <a href="{REPO}/pulls">pull request on GitHub</a> that adds it to <a href="{themes_dir}"><code>crates/app/assets/themes</code></a>, with:</p>
          <ul>
            <li>the <code>.toml</code> file, and its folder of icons if it has one;</li>
            <li>screenshots of the main window in its light and its dark side;</li>
            <li>a <code>SOURCES.txt</code> beside any icons, saying who drew them and under which licence. Icons must be your own or under a licence that lets MDM share them (GPL-3.0), never copied from another program.</li>
          </ul>
          <p>Not sure yet? <a href="{REPO}/discussions">Show it in the discussions</a> first. The <a href="/contributing.html">contributing guide</a> explains how pull requests work here.</p>
        </li>
      </ol>
      {page_tools("website/content/themes.toml", "/themes.html", "Themes")}
      {cta_band()}
    </div>"""
    write("/themes.html", f"Themes — {NAME}",
          f"{len(themes)} built-in looks for {NAME}, each light and dark: "
          + ", ".join(t["name"] for t in themes) + ". Or make your own in a text file.",
          body, section="themes", jsonld=[crumbs_ld(trail)], priority="0.7",
          src=["website/content/themes.toml", "docs/themes.md"])


def copy_feature_images() -> None:
    dst = OUT / "help" / "images"
    for name in FEATURE_IMAGES:
        src = ROOT / "docs" / "images" / name
        if src.is_file():
            (dst / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst / name)


# ---- For AI assistants and search: llms.txt, llms-full.txt (llmstxt.org) ----------------------

def build_llms() -> None:
    """llms.txt: website/llms.txt (what MDM is, the main pages) and, made here, every help page
    (as Markdown) and question. llms-full.txt: all of it in one file. Built from the same
    sources as the pages, so it never drifts from them."""
    head_md = fill((WEB / "llms.txt").read_text("utf-8")).strip()
    order = [p for _, pages in doc_sections() for _, p in pages]
    rank = {f"/help/{p[:-3]}.md": i for i, p in enumerate(order)}
    docs = sorted((d for d in DOCS_MD if d[0] in rank), key=lambda d: rank[d[0]])
    lines = [head_md, "", "## Help pages", ""]
    lines += [f"- [{t}]({SITE}{p}): {d}" for p, t, d, _ in docs]
    lines += ["", "## Questions and answers", ""]
    lines += [f"- [{q}]({SITE}{p})" for q, p, _ in FAQ_MD]
    lines += ["", "## Optional", "",
              f"- [Everything above in one file]({SITE}/llms-full.txt): the help pages and answers, as Markdown"]
    if (OUT / "automation-api.schema.json").is_file():
        lines.append(f"- [Automation API schema]({SITE}/automation-api.schema.json): JSON Schema of the local "
                     "channel other programs use to list, add and control downloads")
    (OUT / "llms.txt").write_text("\n".join(lines) + "\n", "utf-8", newline="\n")
    full = [head_md, ""]
    for p, _, _, text in docs:
        full += ["", "---", "", f"Source: {SITE}{p}", "", text.strip(), ""]
    full += ["", "---", "", "# Questions and answers", ""]
    for q, p, a in FAQ_MD:
        a = re.sub(r"\]\((/[^)\s]*)\)", lambda m: f"]({SITE}{m.group(1)})", a.replace("{{REPO}}", REPO))
        full += [f"## {q}", "", f"Source: {SITE}{p}", "", a.strip(), ""]
    (OUT / "llms-full.txt").write_text("\n".join(full) + "\n", "utf-8", newline="\n")


# ---- Static files, sitemap, robots ------------------------------------------------------------

def copy_static() -> None:
    # Emptied rather than removed: a preview server may be running in it.
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.iterdir():
        shutil.rmtree(old) if old.is_dir() else old.unlink()
    for item in WEB.iterdir():
        # content/: the pages' sources; ratings/ and markdown/: the site's Workers, deployed on
        # their own.
        if item.name in ("content", "ratings", "markdown") or item.suffix == ".html":
            continue
        if item.name == "vitrine":
            # Vitrine's scripts and stylesheets; its lock file stays home.
            shutil.copytree(item, OUT / item.name, ignore=shutil.ignore_patterns("*.json"))
        elif item.is_dir():
            shutil.copytree(item, OUT / item.name)
        else:
            shutil.copy2(item, OUT / item.name)
    shutil.copy2(ROOT / "docs" / "images" / "social-preview.png", OUT / "assets" / "social.png")
    # The automation API's JSON Schema, at the address its "$id" names.
    schema = ROOT / "docs" / "automation-api.schema.json"
    if schema.is_file():
        shutil.copy2(schema, OUT / "automation-api.schema.json")
    (OUT / "CNAME").write_text("misterdownloadmanager.com\n", "utf-8")
    (OUT / ".nojekyll").write_text("", "utf-8")
    (OUT / "site.webmanifest").write_text(json.dumps({
        "name": NAME, "short_name": "MDM", "start_url": "/", "display": "browser",
        "background_color": "#ffffff", "theme_color": "#0f7b0f",
        "icons": [{"src": "/assets/logo-640.png", "sizes": "640x640", "type": "image/png"},
                  {"src": "/assets/apple-touch-icon.png", "sizes": "180x180", "type": "image/png"}],
    }, indent=2), "utf-8")


def bust_caches() -> None:
    """Every page asks for /styles.css, /main.js, /bench.js and Vitrine's files by their content
    hash, so a browser never pairs a new page with an old cached stylesheet."""
    import hashlib
    tags = {}
    fonts_css = tuple(f"vendor/fonts/{f.name}" for f in sorted((OUT / "vendor" / "fonts").glob("*.css")))
    for name in ("styles.css", "main.js", "bench.js", "rate.js") + tuple(f"vitrine/{n}" for n in vitrine.FILES) + fonts_css:
        tags[name] = hashlib.sha256((OUT / name).read_bytes()).hexdigest()[:10]
    for page in OUT.rglob("*.html"):
        text = page.read_text("utf-8")
        new = text
        for name, h in tags.items():
            new = new.replace(f'"/{name}"', f'"/{name}?v={h}"')
        if new != text:
            page.write_text(new, "utf-8", newline="\n")


def markdown_twins() -> int:
    """Every page, in every language, gets its Markdown beside it (pagemd.twin(): /x.html ->
    /x.md, /x/ -> /x/index.md) and names it in its <head>. The help pages' are their source
    (build_help); the others are made from the built page. website/markdown/ is the Worker that
    can answer `Accept: text/markdown` with them."""
    made = 0
    for page in sorted(OUT.rglob("*.html")):
        rel = page.relative_to(OUT).as_posix()
        if rel == "404.html" or rel.endswith("/404.html"):
            continue
        text = page.read_text("utf-8")
        if '<meta name="robots" content="noindex">' in text:
            continue
        path = "/" + (rel[: -len("index.html")] if rel == "index.html" or rel.endswith("/index.html") else rel)
        twin = pagemd.twin(path)
        if not twin:
            continue
        target = OUT / twin.lstrip("/")
        if not target.is_file():
            target.write_text(pagemd.to_markdown(text, SITE + path), "utf-8", newline="\n")
            made += 1
        # The page's own twin, in its own language (a translated help page came with the English one).
        new = re.sub(r'(<link rel="alternate" type="text/markdown" href=")[^"]*(">)', rf"\g<1>{twin}\g<2>", text, count=1)
        if 'type="text/markdown"' not in new and "</head>" in new:
            new = new.replace("</head>", f'  <link rel="alternate" type="text/markdown" href="{twin}">\n</head>', 1)
        if new != text:
            page.write_text(new, "utf-8", newline="\n")
    return made


def finish(available: dict[str, list[str]]) -> None:
    bust_caches()
    markdown_twins()
    # One sitemap per language under an index, each page with its languages (sitei18n).
    sitei18n.sitemaps(OUT, SITE, PAGES, available, lastmods())
    # For AI tools and agents (agents.py, website/content/agents.md): robots.txt with Content
    # Signals, /.well-known/api-catalog, /.well-known/mcp/server-card.json.
    (OUT / "robots.txt").write_text(agents.robots(SITE), "utf-8")
    agents.write(OUT, SITE, REPO, VERSION, ROOT, ratings_on())


def main() -> None:
    # The lightbox and dialogs are Vitrine (anefzaoui/vitrine, anefzaoui/vitrine-modal), vendored in
    # website/vitrine/ at the commits vitrine.lock.json pins: an edited copy is refused here.
    bad = vitrine.problems()
    if bad:
        sys.exit("website/vitrine/ doesn't match vitrine.lock.json (change Vitrine upstream, then "
                 "`python tools/website/vitrine.py fetch`):\n  " + "\n  ".join(bad))
    STATS.update(repo_stats())
    # The exact star count for the star band: this build's, else the last known (website/content).
    known_stars = tallies.stars(int(STATS["stars_n"]) if STATS.get("stars_n") else None).get("stars")
    if known_stars:
        STATS["stars_n"] = str(known_stars)
    STORES.update(tallies.stores())
    DOWNLOADS.update(tallies.downloads())
    RATINGS.update(tallies.ratings(RATINGS_API, save=RATINGS_API == RATINGS_API_LIVE))
    load_crew()
    write_gaps()
    copy_static()
    build_templated("index.html", "/", "home", "1.0")
    build_templated("download.html", "/download.html", "download", "0.9")
    build_templated("benchmark.html", "/benchmark.html", "bench", "0.8")
    build_templated("idm-alternative.html", "/idm-alternative.html", "compare", "0.9")
    build_templated("android.html", "/android.html", "android", "0.9")
    build_templated("404.html", "/404.html", "", "0")
    build_help()
    build_faq()
    build_news()
    build_languages()
    build_repo_pages()
    build_contributors()
    build_press()
    build_content_pages()
    build_features()
    build_whats_new()
    build_themes()
    copy_feature_images()
    build_llms()
    # The same pages in every language with a catalog (i18n/site/<lang>.json), under /<lang>/.
    # MDM_SITE_ENGLISH_ONLY=1 (translate_site.py's own build): English pages only.
    only = ["none"] if os.environ.get("MDM_SITE_ENGLISH_ONLY") == "1" else None
    # MDM_SITE_LANGS=de,ar,ja: only these languages besides English (a quicker local check).
    if not only and os.environ.get("MDM_SITE_LANGS"):
        only = [c.strip() for c in os.environ["MDM_SITE_LANGS"].split(",") if c.strip()]
    # MDM_SITE_PREVIEW=1: the English pages with their language picker, nothing translated (fast).
    available = sitei18n.localize(OUT, SITE, only, translated=os.environ.get("MDM_SITE_PREVIEW") != "1")
    per_language_pages(available)
    finish(available)
    langs = len({c for v in available.values() for c in v})
    print(f"{len(PAGES)} pages in {langs} language(s) -> {OUT}")
    # The search-engine checks over every built page (seo_check.py): a full build that fails one
    # of its errors stops here, before the Website workflow publishes it. A partial build (some
    # languages, English only, the preview) links to languages it didn't build: report only.
    full = not (only or os.environ.get("MDM_SITE_PREVIEW") == "1")
    if seo_check.main([str(OUT), "--site", SITE]) and full:
        sys.exit("error: the built site fails the search-engine checks above (tools/website/seo_check.py)")
    if "--serve" in sys.argv:
        import http.server
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(OUT))
        print("http://127.0.0.1:8765/")
        http.server.ThreadingHTTPServer(("127.0.0.1", 8765), handler).serve_forever()


if __name__ == "__main__":
    main()
