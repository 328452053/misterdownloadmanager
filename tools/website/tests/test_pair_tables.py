"""A comparison page's tables: each value is named by its column's heading, once escaped."""
import io
import runpy
import unittest
from pathlib import Path
from unittest.mock import patch


class PairTablesTest(unittest.TestCase):
    def setUp(self):
        # build.py looks up the current release at import time.
        with patch("urllib.request.urlopen", return_value=io.BytesIO(b'{"tag_name":"v0.5.2"}')):
            self.pair = runpy.run_path(str(Path(__file__).resolve().parents[1] / "build.py"))["pair_tables"]

    TABLE = ('<table><thead><tr><th></th><th style="text-align: left;">Tom &amp; Jerry</th>'
             '<th>B</th></tr></thead><tbody><tr><td>Price</td><td style="text-align: left;">Free</td>'
             '<td>Free</td></tr></tbody></table>')

    def test_heading_with_ampersand_is_escaped_once(self):
        out = self.pair(self.TABLE)
        self.assertIn('data-label="Tom &amp; Jerry"', out)
        self.assertNotIn("&amp;amp;", out)

    def test_alignment_and_row_header_stay(self):
        out = self.pair(self.TABLE)
        self.assertIn('<table class="side-pair">', out)
        self.assertIn('<th scope="row">Price</th>', out)
        self.assertIn('<td style="text-align: left;" data-label="Tom &amp; Jerry">Free</td>', out)
        self.assertIn('<td data-label="B">Free</td>', out)


if __name__ == "__main__":
    unittest.main()
