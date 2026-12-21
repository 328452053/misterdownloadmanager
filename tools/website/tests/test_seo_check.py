"""tools/website/seo_check.py on a small made-up site: a good one passes, and each kind of break
the build must stop on fails with its own check's name.

    python -I -m unittest discover -s tools/website/tests -v
"""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import seo_check  # noqa: E402

SITE = "https://misterdownloadmanager.com"
CRUMBS = {"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [
    {"@type": "ListItem", "position": 1, "name": "Home", "item": SITE + "/"},
    {"@type": "ListItem", "position": 2, "name": "Help", "item": SITE + "/help/"}]}
APP = {"@context": "https://schema.org", "@type": "SoftwareApplication", "name": "MDM",
       "operatingSystem": "Windows 10, Android", "applicationCategory": "UtilitiesApplication",
       "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"}}


def page(path: str, *, title: str = "", desc: str = "", canonical: str | None = None, ld: list | None = None,
         body: str = "", noindex: bool = False, raw_ld: str = "") -> str:
    title = title or f"The page at {path}, a title"
    desc = desc if desc is not None else ""
    desc = desc or f"What the page at {path} says, in a description long enough to be shown."
    canonical = SITE + path if canonical is None else canonical
    blocks = "".join(f'<script type="application/ld+json">{json.dumps(x)}</script>' for x in (ld or []))
    blocks += f'<script type="application/ld+json">{raw_ld}</script>' if raw_ld else ""
    head = (f"<title>{title}</title>" if title != "-" else "") + \
           (f'<meta name="description" content="{desc}">' if desc != "-" else "") + \
           (f'<link rel="canonical" href="{canonical}">' if canonical != "-" else "") + \
           ('<meta name="robots" content="noindex">' if noindex else "") + \
           f'<meta property="og:type" content="website"><meta property="og:title" content="{title}">' \
           f'<meta property="og:description" content="{desc}"><meta property="og:url" content="{canonical}">' \
           f'<meta property="og:image" content="{SITE}/social.png"><meta name="twitter:card" content="summary_large_image">'
    return f"<!doctype html><html><head>{head}{blocks}</head><body><h1>Heading</h1>{body}</body></html>"


class Site:
    """A temporary built site: pages by address, a sitemap index and robots.txt."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.pages = {
            "/": page("/", ld=[APP], body='<a href="/help/">Help</a><img src="/social.png" alt="">'),
            "/help/": page("/help/", ld=[CRUMBS], body='<h2 id="x">X</h2><a href="#x">x</a>'),
            "/404.html": page("/404.html", noindex=True),
        }
        self.listed = ["/", "/help/"]
        self.lastmod = "2026-12-01"
        self.robots = f"User-agent: *\nAllow: /\n\nSitemap: {SITE}/sitemap.xml\n"

    def write(self) -> Path:
        for path, doc in self.pages.items():
            f = self.root / (path.lstrip("/") + ("index.html" if path.endswith("/") else ""))
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_text(doc, "utf-8")
        (self.root / "social.png").write_bytes(b"png")
        urls = "".join(f"<url><loc>{SITE}{p}</loc><lastmod>{self.lastmod}</lastmod></url>" for p in self.listed)
        (self.root / "sitemap-en.xml").write_text(
            f'<?xml version="1.0"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{urls}</urlset>', "utf-8")
        (self.root / "sitemap.xml").write_text(
            '<?xml version="1.0"?><sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'
            f"<sitemap><loc>{SITE}/sitemap-en.xml</loc></sitemap></sitemapindex>", "utf-8")
        (self.root / "robots.txt").write_text(self.robots, "utf-8")
        return self.root


class SeoCheckTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.site = Site(Path(self.tmp.name))

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def failed(self) -> list[str]:
        return seo_check.audit(self.site.write(), SITE).failed()

    def test_a_good_site_passes(self) -> None:
        self.assertEqual(self.failed(), [])

    def test_no_title(self) -> None:
        self.site.pages["/help/"] = page("/help/", title="-")
        self.assertIn("title present", self.failed())

    def test_no_description(self) -> None:
        self.site.pages["/help/"] = page("/help/", desc="-")
        self.assertIn("description present", self.failed())

    def test_no_canonical_or_another_page(self) -> None:
        self.site.pages["/help/"] = page("/help/", canonical="-")
        self.assertIn("canonical: the page's own address", self.failed())
        self.site.pages["/help/"] = page("/help/", canonical=SITE + "/")
        self.assertIn("canonical: the page's own address", self.failed())

    def test_page_missing_from_the_sitemap(self) -> None:
        self.site.listed = ["/"]
        self.assertIn("sitemap lists every indexable page", self.failed())

    def test_sitemap_lists_a_page_not_built(self) -> None:
        self.site.listed.append("/gone.html")
        self.assertIn("sitemap lists only built, indexable pages", self.failed())

    def test_sitemap_lists_a_noindex_page(self) -> None:
        self.site.listed.append("/404.html")
        self.assertIn("sitemap lists only built, indexable pages", self.failed())

    def test_unreadable_sitemap_is_reported_by_name(self) -> None:
        check = "sitemaps: readable, each address on the site, dates valid"
        for name in ("sitemap.xml", "sitemap-en.xml"):
            with self.subTest(name=name):
                out = self.site.write()
                (out / name).write_text("<unfinished>", "utf-8")
                report = seo_check.audit(out, SITE)
                self.assertIn(check, report.failed())
                self.assertIn(name, report.failures[check][0])

    def test_bad_sitemap_does_not_hide_the_next_language(self) -> None:
        out = self.site.write()
        index = out / "sitemap.xml"
        first = f"<sitemap><loc>{SITE}/broken.xml</loc></sitemap>"
        index.write_text(index.read_text("utf-8").replace("<sitemap>", first + "<sitemap>"), "utf-8")
        for body in ("<unfinished>", "<html/>"):
            with self.subTest(body=body):
                (out / "broken.xml").write_text(body, "utf-8")
                urls, problems = seo_check.read_sitemaps(out, SITE)
                self.assertCountEqual(urls, self.site.listed)
                self.assertEqual(len(problems), 1)
                self.assertIn("broken.xml", problems[0])

    def test_invalid_dates_are_reported_in_sitemaps_and_structured_data(self) -> None:
        for date in ("2025-02-29", "2026-04-31", "2026-01-01T25:00:00Z", "2026-01-01T12:00+01:60"):
            with self.subTest(date=date):
                self.site.lastmod = date
                self.site.pages["/"] = page("/", ld=[{**APP, "datePublished": date}])
                failed = self.failed()
                self.assertIn("sitemaps: readable, each address on the site, dates valid", failed)
                self.assertIn("JSON-LD: valid, with what its type needs", failed)

    def test_leap_day_and_timestamp_formats(self) -> None:
        for date in ("2024-02-29", "2024-02-29T12:30Z", "2024-02-29T12:30:00.123+03:00",
                     "2024-02-29 12:30:00-0500"):
            with self.subTest(date=date):
                self.site.lastmod = date
                self.site.pages["/"] = page("/", ld=[{**APP, "dateModified": date}])
                self.assertEqual(self.failed(), [])

    def test_jsonld_not_json(self) -> None:
        self.site.pages["/help/"] = page("/help/", raw_ld='{"@context": "https://schema.org", "@type": ')
        self.assertIn("JSON-LD: valid, with what its type needs", self.failed())

    def test_jsonld_lacks_required(self) -> None:
        for broken in (
            {**APP, "offers": {"@type": "Offer"}},  # no price
            {k: v for k, v in APP.items() if k != "name"},
            {**CRUMBS, "itemListElement": [{"@type": "ListItem", "position": 2, "name": "Home", "item": SITE}]},
            {"@context": "https://schema.org", "@type": "FAQPage",
             "mainEntity": [{"@type": "Question", "name": "Why?"}]},
            {"@context": "https://schema.org", "@type": "TechArticle", "headline": "A guide",
             "author": {"@type": "Person"}},
            {"@context": "https://schema.org", "@type": "TechArticle", "headline": "A guide",
             "author": {"@type": "Person", "name": "Ahmed"}, "dateModified": "yesterday"},
            {"@context": "https://schema.org", "@type": "WebSite", "name": "MDM", "url": SITE + "/",
             "potentialAction": {"@type": "SearchAction"}},
        ):
            with self.subTest(broken=broken):
                self.site.pages["/help/"] = page("/help/", ld=[broken])
                self.assertIn("JSON-LD: valid, with what its type needs", self.failed())

    def test_broken_internal_link(self) -> None:
        self.site.pages["/help/"] = page("/help/", body='<a href="/nowhere.html">x</a>')
        self.assertIn("internal links: the page exists", self.failed())

    def test_links_relative_to_the_current_page(self) -> None:
        self.site.pages["/help/"] = page("/help/", body=(
            '<h2 id="x">X</h2><a href="../">Home</a><a href="./?lang=en#%78">X</a>'
            f'<a href="{SITE}.example.org/elsewhere/">External</a>'))
        report = seo_check.audit(self.site.write(), SITE)
        self.assertEqual(report.failed(), [])
        self.assertNotIn("internal links: the #anchor exists", report.failures)

    def test_same_host_links_without_a_scheme(self) -> None:
        self.site.pages["/help/"] = page("/help/", body=(
            '<a href="//misterdownloadmanager.com/missing/">Broken</a>'
            '<a href="//example.org/missing/">External</a>'))
        report = seo_check.audit(self.site.write(), SITE)
        errors = report.failures["internal links: the page exists"]
        self.assertEqual(len(errors), 1)
        self.assertIn("//misterdownloadmanager.com/missing/", errors[0])
        self.assertNotIn("example.org", errors[0])

    def test_anchor_after_a_relative_path(self) -> None:
        self.site.pages["/help/"] = page("/help/", body='<a href="../help/#missing">X</a>')
        report = seo_check.audit(self.site.write(), SITE)
        self.assertEqual(report.failed(), [])
        self.assertIn("internal links: the #anchor exists", report.failures)

    def test_alternates_must_be_indexable_pages_on_this_site(self) -> None:
        for link in (SITE + ".example.org/help/", SITE + "/social.png", SITE + "/404.html"):
            with self.subTest(link=link):
                tags = (f'<link rel="alternate" hreflang="en" href="{SITE}/help/">'
                        f'<link rel="alternate" hreflang="x-default" href="{SITE}/help/">'
                        f'<link rel="alternate" hreflang="de" href="{link}">')
                self.site.pages["/help/"] = page("/help/").replace("</head>", tags + "</head>")
                self.assertIn("hreflang: every alternate is a page", self.failed())

    def test_default_alternate_cannot_stand_in_for_the_pages_own_language(self) -> None:
        tags = f'<link rel="alternate" hreflang="x-default" href="{SITE}/help/">'
        self.site.pages["/help/"] = page("/help/").replace("</head>", tags + "</head>")
        self.assertIn("hreflang: x-default and itself", self.failed())

    def test_alternate_uses_the_language_tag_not_just_the_folder(self) -> None:
        path = "/pt/help/"
        tags = (f'<link rel="alternate" hreflang="pt-PT" href="{SITE}{path}">'
                f'<link rel="alternate" hreflang="x-default" href="{SITE}/help/">')
        self.site.pages[path] = page(path).replace("</head>", tags + "</head>")
        self.site.listed.append(path)
        self.assertEqual(self.failed(), [])

    def test_open_graph_image_host_must_match_the_site(self) -> None:
        self.site.pages["/help/"] = page("/help/").replace(SITE + "/social.png", SITE + ".example.org/social.png")
        self.assertIn("Open Graph image is a built file", self.failed())

    def test_image_without_alt(self) -> None:
        self.site.pages["/help/"] = page("/help/", body='<img src="/social.png">')
        self.assertIn("images: alt attribute", self.failed())

    def test_two_h1(self) -> None:
        self.site.pages["/help/"] = page("/help/", body="<h1>Again</h1>")
        self.assertIn("h1: exactly one", self.failed())

    def test_robots_without_sitemap(self) -> None:
        self.site.robots = "User-agent: *\nAllow: /\n"
        self.assertIn("robots.txt names the sitemap", self.failed())

    def test_warnings_never_fail(self) -> None:
        self.site.pages["/help/"] = page("/help/", title="x" * 90, desc="short")
        self.assertEqual(self.failed(), [])
        checks = seo_check.audit(self.site.write(), SITE).checks
        self.assertEqual(checks["title at most 70 characters"][1], 1)

    def test_main_exit_code(self) -> None:
        self.assertEqual(seo_check.main([str(self.site.write()), "--site", SITE]), 0)
        self.site.pages["/help/"] = page("/help/", title="-")
        self.assertEqual(seo_check.main([str(self.site.write()), "--site", SITE]), 1)


if __name__ == "__main__":
    unittest.main()
