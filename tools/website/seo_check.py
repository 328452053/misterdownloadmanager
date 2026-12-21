"""The built site's search-engine checks: every page, in every language, as a search engine reads it.

    python tools/website/seo_check.py                 # target/site, errors fail (exit 1)
    python tools/website/seo_check.py --table         # every check with its counts, as Markdown
    python tools/website/seo_check.py --json out.json # the same counts and each failure, for a report

build.py runs it at the end of every build, so the Website workflow stops before publishing a page
that breaks one of the errors below. Nothing here reads the network: only target/site.

Errors (the build fails): a page without its title, description or canonical address (or a
canonical that isn't the page's own address); an indexable page missing from its language's
sitemap, or a sitemap address with no page behind it; a sitemap's lastmod that isn't a date; a
JSON-LD block that isn't JSON, or lacks what its type needs (REQUIRED below, from schema.org and
Google's structured-data documentation, linked there); a page with no h1 or more than one; an
<img> without an alt attribute (alt="" is right for a decorative one); a link to a page of the
site that doesn't exist; an hreflang alternate that points at no page; robots.txt that doesn't
name the sitemap.

Warnings (counted in the report, never fail): a title over 70 characters or a description outside
50-170 (where search results cut them, roughly), and a title or a description that another page of
the same language has too.
"""
from __future__ import annotations

import argparse
import datetime
import html
import json
import re
import sys
import xml.etree.ElementTree as ET
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urljoin, urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sitei18n  # noqa: E402  (the site's languages)

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "target" / "site"
SITE = "https://misterdownloadmanager.com"
SM = "{http://www.sitemaps.org/schemas/sitemap/0.9}"

# What each structured-data type needs here. Google's documentation (what it reads for a rich
# result) and schema.org's (what makes the type mean something), checked on 2026-12-13:
#  SoftwareApplication: name, offers.price; a rating only as AggregateRating with its value and count
#    https://developers.google.com/search/docs/appearance/structured-data/software-app
#  BreadcrumbList: itemListElement, each ListItem with position, name and item (the last may omit item)
#    https://developers.google.com/search/docs/appearance/structured-data/breadcrumb
#  FAQPage: mainEntity of Question, each with name and acceptedAnswer.text
#    https://schema.org/FAQPage (Google stopped showing FAQ rich results in 2026; the markup stays valid)
#  QAPage: mainEntity Question with name, answerCount and acceptedAnswer or suggestedAnswer (text)
#    https://developers.google.com/search/docs/appearance/structured-data/qapage
#  Article / TechArticle: no required property; headline, author.name and ISO dates when given
#    https://developers.google.com/search/docs/appearance/structured-data/article
#  Organization: name, url; Person: name; WebSite: name, url
#    https://developers.google.com/search/docs/appearance/structured-data/organization
#    https://developers.google.com/search/docs/appearance/site-names
#  HowTo: name, step (each with text)  https://schema.org/HowTo
#  Dataset: name, description  https://developers.google.com/search/docs/appearance/structured-data/dataset
REQUIRED = {
    "SoftwareApplication": ["name", "offers", "operatingSystem", "applicationCategory"],
    "MobileApplication": ["name", "offers", "operatingSystem", "applicationCategory"],
    "Dataset": ["name", "description"],
    "BreadcrumbList": ["itemListElement"],
    "FAQPage": ["mainEntity"],
    "QAPage": ["mainEntity"],
    "TechArticle": ["headline", "author"],
    "Article": ["headline", "author"],
    "WebPage": ["name"],
    "CollectionPage": ["name"],
    "Organization": ["name", "url"],
    "Person": ["name"],
    "WebSite": ["name", "url"],
    "HowTo": ["name", "step"],
    "ItemList": ["itemListElement"],
}
ISO_DATE = re.compile(r"\d{4}-\d{2}-\d{2}([T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?[0-5]\d)?)?")

TITLE_MAX = 70
DESC_MIN, DESC_MAX = 50, 170


def iso_date(value: str) -> datetime.date | None:
    """Check the whole timestamp, keeping its local calendar day for the sitemap comparison."""
    if not ISO_DATE.fullmatch(value):
        return None
    try:
        return datetime.datetime.fromisoformat(value).date()
    except ValueError:
        return None


@dataclass
class Page:
    path: str  # the address: /help/x.html, /de/, /
    lang: str
    title: str = ""
    desc: str = ""
    canonical: str = ""
    noindex: bool = False
    refresh: bool = False
    og: dict[str, str] = field(default_factory=dict)
    twitter: dict[str, str] = field(default_factory=dict)
    hreflang: dict[str, str] = field(default_factory=dict)
    h1: int = 0
    imgs_no_alt: int = 0
    imgs: int = 0
    links: list[str] = field(default_factory=list)
    ids: set[str] = field(default_factory=set)
    ld: list[str] = field(default_factory=list)


class Reader(HTMLParser):
    def __init__(self, page: Page) -> None:
        super().__init__(convert_charrefs=True)
        self.p = page
        self.in_title = False
        self.in_ld = False
        self.buf: list[str] = []
        self.raw = 0  # inside <template> (its links and pictures aren't the page's yet)

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        a = {k: (v or "") for k, v in attrs}
        p = self.p
        if a.get("id"):
            p.ids.add(a["id"])
        if tag == "a" and a.get("name"):
            p.ids.add(a["name"])
        if tag == "template":
            self.raw += 1
        if self.raw:
            return
        if tag == "title":
            self.in_title, self.buf = True, []
        elif tag == "meta":
            name, prop = a.get("name", "").lower(), a.get("property", "").lower()
            if name == "description":
                p.desc = a.get("content", "")
            elif name == "robots" and "noindex" in a.get("content", ""):
                p.noindex = True
            elif name.startswith("twitter:"):
                p.twitter[name] = a.get("content", "")
            elif prop.startswith("og:"):
                p.og.setdefault(prop, a.get("content", ""))
            elif a.get("http-equiv", "").lower() == "refresh":
                p.refresh = True
        elif tag == "link":
            rel = a.get("rel", "").lower()
            if rel == "canonical":
                p.canonical = a.get("href", "")
            elif rel == "alternate" and a.get("hreflang"):
                p.hreflang[a["hreflang"].lower()] = a.get("href", "")
        elif tag == "h1":
            p.h1 += 1
        elif tag == "img":
            p.imgs += 1
            if "alt" not in a:
                p.imgs_no_alt += 1
        elif tag == "a" and a.get("href"):
            p.links.append(a["href"])
        elif tag == "script" and a.get("type") == "application/ld+json":
            self.in_ld, self.buf = True, []

    def handle_endtag(self, tag: str) -> None:
        if tag == "template" and self.raw:
            self.raw -= 1
        if tag == "title" and self.in_title:
            self.p.title, self.in_title = "".join(self.buf).strip(), False
        elif tag == "script" and self.in_ld:
            self.p.ld.append("".join(self.buf))
            self.in_ld = False

    def handle_data(self, data: str) -> None:
        if self.in_title or self.in_ld:
            self.buf.append(data)


def address(rel: str) -> str:
    """target/site-relative file -> the address it is served at."""
    if rel == "index.html":
        return "/"
    if rel.endswith("/index.html"):
        return "/" + rel[: -len("index.html")]
    return "/" + rel


def page_lang(path: str, codes: set[str]) -> str:
    first = path.strip("/").split("/", 1)[0]
    return first if first in codes else "en"


def read_pages(out: Path) -> dict[str, Page]:
    # The language folders (sitei18n.LANGS): /faq/ and /help/ have an index.html too.
    codes = {c for c, *_ in sitei18n.LANGS}
    pages = {}
    for f in sorted(out.rglob("*.html")):
        rel = f.relative_to(out).as_posix()
        if rel.split("/", 1)[0] in ("vendor", "vitrine", "bench", "assets", "markdown", ".well-known"):
            continue
        path = address(rel)
        p = Page(path, page_lang(path, codes))
        Reader(p).feed(f.read_text("utf-8"))
        pages[path] = p
    return pages


def target_of(href: str, base: str, site: str) -> tuple[str, str] | None:
    """A link to a page of this site -> (address, fragment); None for anything else."""
    origin = urlsplit(site)
    u = urlsplit(urljoin(site + base, href))
    if u.scheme != origin.scheme or u.netloc.lower() != origin.netloc.lower():
        return None
    return u.path or "/", unquote(u.fragment)


_FILES: dict[Path, set[str]] = {}


def exists(out: Path, path: str) -> bool:
    """Whether `path` is served from the built site (its files listed once: thousands of links)."""
    if out not in _FILES:
        _FILES[out] = {f.relative_to(out).as_posix() for f in out.rglob("*") if f.is_file()}
    files = _FILES[out]
    rel = unquote(path).lstrip("/")
    if not rel or rel.endswith("/"):
        return rel + "index.html" in files
    return rel in files or rel + "/index.html" in files


# ---- JSON-LD ------------------------------------------------------------------------------------

def types_of(node: dict) -> list[str]:
    t = node.get("@type", [])
    return [t] if isinstance(t, str) else list(t)


def ld_problems(node, top: bool = True) -> list[str]:
    """What a JSON-LD node lacks, for its own type and the nodes it holds. REQUIRED applies to a
    block's own item (and @graph's): a node inside one (`about`: the app by its name) is a mention."""
    out: list[str] = []
    if isinstance(node, list):
        for n in node:
            out += ld_problems(n, top)
        return out
    if not isinstance(node, dict):
        return out
    if "@graph" in node:
        return ld_problems(node["@graph"], True)
    for t in types_of(node):
        for k in REQUIRED.get(t, []) if top else []:
            v = node.get(k)
            if v in (None, "", [], {}):
                out.append(f"{t} lacks {k}")
        if t in ("SoftwareApplication", "MobileApplication") and top:
            offer = node.get("offers") or {}
            offers = offer if isinstance(offer, list) else [offer]
            if not offers or any("price" not in o for o in offers):
                out.append("SoftwareApplication offers lack price")
            r = node.get("aggregateRating")
            if r and (r.get("ratingValue") in (None, "") or not (r.get("ratingCount") or r.get("reviewCount"))):
                out.append("AggregateRating lacks ratingValue or ratingCount")
        if t == "BreadcrumbList":
            items = node.get("itemListElement") or []
            for i, it in enumerate(items):
                if it.get("position") != i + 1:
                    out.append(f"BreadcrumbList item {i + 1} has position {it.get('position')}")
                if not it.get("name"):
                    out.append(f"BreadcrumbList item {i + 1} lacks name")
                if not it.get("item") and i != len(items) - 1:
                    out.append(f"BreadcrumbList item {i + 1} lacks item")
        if t == "FAQPage":
            qs = node.get("mainEntity") or []
            for q in qs if isinstance(qs, list) else [qs]:
                if not q.get("name") or not (q.get("acceptedAnswer") or {}).get("text"):
                    out.append("FAQPage Question lacks name or acceptedAnswer.text")
        if t == "QAPage":
            q = node.get("mainEntity") or {}
            ans = q.get("acceptedAnswer") or q.get("suggestedAnswer")
            if not q.get("name") or "answerCount" not in q or not ans:
                out.append("QAPage Question lacks name, answerCount or an answer")
            for a in ans if isinstance(ans, list) else [ans] if ans else []:
                if not a.get("text"):
                    out.append("QAPage Answer lacks text")
        if t in ("TechArticle", "Article"):
            if len(str(node.get("headline", ""))) > 110:
                out.append(f"{t} headline over 110 characters")
            a = node.get("author") or {}
            for one in a if isinstance(a, list) else [a]:
                if not one.get("name"):
                    out.append(f"{t} author lacks name")
        if t == "HowTo":
            steps = node.get("step") or []
            if any(not (s.get("text") or s.get("itemListElement")) for s in steps):
                out.append("HowTo step lacks text")
        if t == "WebSite" and node.get("potentialAction"):
            out.append("WebSite has a SearchAction but the site has no search")
        for k in ("datePublished", "dateModified", "dateCreated", "uploadDate"):
            if k in node and iso_date(str(node[k])) is None:
                out.append(f"{t} {k} isn't an ISO 8601 date: {node[k]!r}")
    for k, v in node.items():
        if isinstance(v, (dict, list)) and k != "@context":
            out += ld_problems(v, False)
    return out


def ld_check(p: Page) -> tuple[list[str], list[str]]:
    """(the page's top-level types, its problems)."""
    kinds, probs = [], []
    for raw in p.ld:
        try:
            node = json.loads(raw)
        except json.JSONDecodeError as e:
            probs.append(f"JSON-LD isn't JSON: {e.msg} at {e.pos}")
            continue
        for n in node if isinstance(node, list) else [node]:
            if not isinstance(n, dict) or not n.get("@type"):
                probs.append("JSON-LD block without @type")
                continue
            if "schema.org" not in str(n.get("@context", "")):
                probs.append("JSON-LD block without schema.org @context")
            kinds += types_of(n)
            probs += ld_problems(n)
    return kinds, probs


# ---- Sitemaps -----------------------------------------------------------------------------------

def read_sitemaps(out: Path, site: str) -> tuple[dict[str, str], list[str]]:
    """{address: lastmod} over every sitemap the index names, and the problems found."""
    probs: list[str] = []
    urls: dict[str, str] = {}
    idx = out / "sitemap.xml"
    if not idx.is_file():
        return urls, ["sitemap.xml missing"]

    def read_root(path: Path) -> ET.Element | None:
        try:
            return ET.parse(path).getroot()
        except (ET.ParseError, LookupError, OSError, ValueError) as exc:
            probs.append(f"{path.name}: cannot read sitemap XML: {exc}")
            return None

    root = read_root(idx)
    if root is None:
        return urls, probs
    maps = []
    if root.tag == f"{SM}sitemapindex":
        for s in root.findall(f"{SM}sitemap"):
            loc = s.findtext(f"{SM}loc", "")
            name = loc[len(site):].lstrip("/") if loc.startswith(site) else ""
            if not name or not (out / name).is_file():
                probs.append(f"sitemap index names {loc}, not built")
                continue
            maps.append(out / name)
    else:
        maps.append(idx)
    today = datetime.date.today()
    for m in maps:
        doc = root if m == idx else read_root(m)
        if doc is None:
            continue
        if doc.tag != f"{SM}urlset":
            probs.append(f"{m.name}: expected a sitemap urlset, got {doc.tag}")
            continue
        for u in doc.findall(f"{SM}url"):
            loc = u.findtext(f"{SM}loc", "")
            if not loc.startswith(site):
                probs.append(f"{m.name}: {loc} is not on {site}")
                continue
            lastmod = u.findtext(f"{SM}lastmod")
            if lastmod is not None:
                day = iso_date(lastmod)
                if day is None:
                    probs.append(f"{m.name}: {loc} lastmod {lastmod!r} isn't a date")
                elif day > today + datetime.timedelta(days=1):
                    probs.append(f"{m.name}: {loc} lastmod {lastmod} is in the future")
            path = loc[len(site):] or "/"
            if path in urls:
                probs.append(f"{m.name}: {loc} listed twice")
            urls[path] = lastmod or ""
    return urls, probs


# ---- The checks ---------------------------------------------------------------------------------

@dataclass
class Report:
    pages: int = 0
    checks: dict[str, list[int]] = field(default_factory=dict)  # name -> [checked, failed]
    failures: dict[str, list[str]] = field(default_factory=lambda: defaultdict(list))
    errors: set[str] = field(default_factory=set)  # names that fail the build
    ld_types: Counter = field(default_factory=Counter)
    ld_pages: dict[str, list[int]] = field(default_factory=dict)  # type -> [pages, pages with problems]

    def check(self, name: str, ok: bool, what: str, error: bool = True) -> None:
        c = self.checks.setdefault(name, [0, 0])
        c[0] += 1
        if error:
            self.errors.add(name)
        if not ok:
            c[1] += 1
            self.failures[name].append(what)

    def failed(self) -> list[str]:
        return [n for n in self.checks if n in self.errors and self.checks[n][1]]


def audit(out: Path = OUT, site: str = SITE) -> Report:
    r = Report()
    _FILES.pop(out, None)
    pages = read_pages(out)
    indexable = {k: p for k, p in pages.items() if not p.noindex and not p.refresh}
    page_urls = {site + path for path in indexable}
    language_tags = {code: tag.lower() for code, tag, *_ in [sitei18n.ENGLISH, *sitei18n.LANGS]}
    r.pages = len(pages)
    by_lang_title: dict[str, Counter] = defaultdict(Counter)
    by_lang_desc: dict[str, Counter] = defaultdict(Counter)
    for p in indexable.values():
        by_lang_title[p.lang][p.title] += 1
        by_lang_desc[p.lang][p.desc] += 1
    for path, p in sorted(pages.items()):
        if p.refresh:
            continue  # a redirect page: it names its target, nothing else
        r.check("title present", bool(p.title), path)
        r.check("description present", bool(p.desc), path)
        if p.noindex:
            r.check("h1: exactly one", p.h1 == 1, f"{path} ({p.h1})")
            r.check("images: alt attribute", p.imgs_no_alt == 0, f"{path} ({p.imgs_no_alt})")
            continue
        r.check("canonical: the page's own address", p.canonical == site + path, f"{path} -> {p.canonical or 'none'}")
        r.check(f"title at most {TITLE_MAX} characters", len(p.title) <= TITLE_MAX, f"{path} ({len(p.title)})", error=False)
        r.check(f"description {DESC_MIN}-{DESC_MAX} characters", DESC_MIN <= len(p.desc) <= DESC_MAX,
                f"{path} ({len(p.desc)})", error=False)
        r.check("title unique in its language", by_lang_title[p.lang][p.title] == 1, f"{path}: {p.title}", error=False)
        r.check("description unique in its language", by_lang_desc[p.lang][p.desc] == 1, f"{path}", error=False)
        need = ("og:title", "og:description", "og:url", "og:image", "og:type")
        r.check("Open Graph: title, description, url, image, type", all(p.og.get(k) for k in need),
                f"{path} lacks {[k for k in need if not p.og.get(k)]}")
        r.check("Open Graph url = canonical", p.og.get("og:url") == p.canonical, path)
        img = p.og.get("og:image", "")
        r.check("Open Graph image is a built file", img.startswith(site + "/") and exists(out, urlsplit(img).path), f"{path}: {img}")
        r.check("Twitter card", bool(p.twitter.get("twitter:card")), path)
        r.check("h1: exactly one", p.h1 == 1, f"{path} ({p.h1})")
        r.check("images: alt attribute", p.imgs_no_alt == 0, f"{path} ({p.imgs_no_alt} of {p.imgs})")
        if p.hreflang:
            bad = [h for h in p.hreflang.values() if h not in page_urls]
            r.check("hreflang: every alternate is a page", not bad, f"{path}: {bad[:3]}")
            # x-default points at the English page even when its own en link is missing.
            own = p.hreflang.get(language_tags[p.lang])
            r.check("hreflang: x-default and itself", "x-default" in p.hreflang and own == p.canonical, path)
        broken, anchors = [], []
        for href in p.links:
            t = target_of(html.unescape(href), path, site)
            if not t:
                continue
            tpath, frag = t
            if tpath.endswith((".xml", ".txt", ".md", ".json", ".png", ".webp", ".svg", ".zip", ".ico", ".pdf", ".css", ".js")):
                if not exists(out, tpath):
                    broken.append(href)
                continue
            if not exists(out, tpath):
                broken.append(href)
            elif frag and tpath in pages and frag not in pages[tpath].ids:
                anchors.append(href)
        r.check("internal links: the page exists", not broken, f"{path}: {sorted(set(broken))[:5]}")
        r.check("internal links: the #anchor exists", not anchors, f"{path}: {sorted(set(anchors))[:5]}", error=False)
        kinds, probs = ld_check(p)
        r.check("JSON-LD: valid, with what its type needs", not probs, f"{path}: {probs[:3]}")
        # Google: "Don't use QAPage markup for FAQ pages" (the site's own answers): FAQPage.
        r.check("JSON-LD: no QAPage on the site's own FAQ pages", not ("QAPage" in kinds and "/faq/" in path), path)
        if p.lang != "en":
            steps = re.findall(r'"item":\s*"(' + re.escape(site) + r'/[^"]*)"', " ".join(p.ld))
            other = [u for u in steps if not u.startswith(f"{site}/{p.lang}/")]
            r.check("JSON-LD: breadcrumb steps in the page's language", not other, f"{path}: {other[:2]}", error=False)
        for k in set(kinds):
            r.ld_types[k] += 1
            c = r.ld_pages.setdefault(k, [0, 0])
            c[0] += 1
            c[1] += bool(probs)
    # The sitemaps.
    urls, probs = read_sitemaps(out, site)
    r.check("sitemaps: readable, each address on the site, dates valid", not probs, "; ".join(probs[:5]))
    for path in sorted(indexable):
        if path.endswith("/404.html") or path == "/404.html":
            continue
        r.check("sitemap lists every indexable page", path in urls, path)
    for path in sorted(urls):
        r.check("sitemap lists only built, indexable pages", path in indexable, path)
    r.check("sitemap: lastmod on every address", all(urls.values()), f"{sum(not v for v in urls.values())} without", error=False)
    # robots.txt and the 404 page.
    robots = (out / "robots.txt").read_text("utf-8") if (out / "robots.txt").is_file() else ""
    r.check("robots.txt names the sitemap", f"Sitemap: {site}/sitemap.xml" in robots, "robots.txt")
    r.check("robots.txt blocks nothing", not re.search(r"(?mi)^Disallow:\s*/\s*$", robots), "robots.txt")
    nf = pages.get("/404.html")
    r.check("404 page exists and is noindex", bool(nf and nf.noindex), "/404.html")
    return r


def table(r: Report) -> str:
    rows = ["| Check | Kind | Checked | Failed |", "|---|---|---:|---:|"]
    for name, (n, bad) in r.checks.items():
        rows.append(f"| {name} | {'error' if name in r.errors else 'warning'} | {n} | {bad} |")
    rows += ["", "| JSON-LD type | Pages | Pages with a problem |", "|---|---:|---:|"]
    for k, (n, bad) in sorted(r.ld_pages.items()):
        rows.append(f"| {k} | {n} | {bad} |")
    return "\n".join(rows)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("site_dir", nargs="?", default=str(OUT))
    ap.add_argument("--site", default=SITE)
    ap.add_argument("--table", action="store_true", help="every check's counts as a Markdown table")
    ap.add_argument("--json", help="write the counts and each failure here")
    ap.add_argument("--show", type=int, default=5, help="failures shown per check")
    args = ap.parse_args(argv)
    r = audit(Path(args.site_dir), args.site)
    if args.json:
        Path(args.json).write_text(json.dumps({"pages": r.pages, "checks": r.checks, "errors": sorted(r.errors),
                                               "ld": r.ld_pages, "failures": r.failures}, indent=1), "utf-8")
    if args.table:
        print(table(r))
    bad = r.failed()
    for name in r.checks:
        if r.checks[name][1] and (name in bad or args.table):
            kind = "error" if name in bad else "warning"
            print(f"{kind}: {name}: {r.checks[name][1]} of {r.checks[name][0]}", file=sys.stderr)
            for f in r.failures[name][: args.show]:
                print(f"    {f}", file=sys.stderr)
    print(f"seo_check: {r.pages} pages, {len(r.checks)} checks, "
          + (f"{len(bad)} failed: {', '.join(bad)}" if bad else "every error check passed"))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
