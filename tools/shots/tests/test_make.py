"""tools/shots/make.py's arrows, heading ids and colours (python -I -m unittest discover -s
tools/shots/tests). The drawing tests need Pillow and are skipped without it; the geometry needs
nothing."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import make  # noqa: E402

try:
    import PIL  # noqa: F401
    HAVE_PIL = True
except ImportError:
    HAVE_PIL = False

SIZE = (400, 300)
RECT = (200, 100, 80, 20)  # x, y, w, h: a checkbox's label in the picture


def luminance(c) -> float:
    def ch(v):
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = c[:3]
    return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)


def contrast(a, b) -> float:
    la, lb = sorted((luminance(a), luminance(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


class Geometry(unittest.TestCase):
    def test_left_points_at_the_left_edge_middle(self):
        tail, tip = make.arrow_points(RECT, {"from": "left"}, SIZE)
        self.assertEqual(tip, (200 - make.ARROW_GAP, 110))
        self.assertEqual(tail, (200 - make.ARROW_GAP - make.ARROW_LEN, 110))

    def test_start_is_left_and_mirrors_in_rtl(self):
        self.assertEqual(make.arrow_points(RECT, {"from": "start"}, SIZE),
                         make.arrow_points(RECT, {"from": "left"}, SIZE))
        tail, tip = make.arrow_points(RECT, {"from": "start"}, SIZE, rtl=True)
        self.assertEqual(tip, (280 + make.ARROW_GAP, 110))
        self.assertGreater(tail[0], tip[0])
        self.assertEqual(make.side_vector("end", rtl=True), (-1.0, 0.0))

    def test_default_side_is_start(self):
        self.assertEqual(make.arrow_points(RECT, {}, SIZE), make.arrow_points(RECT, {"from": "left"}, SIZE))

    def test_diagonal_points_at_the_corner(self):
        tail, tip = make.arrow_points(RECT, {"from": "top-right"}, SIZE)
        self.assertLess(abs(tip[0] - (280 + make.ARROW_GAP / 2 ** 0.5)), 1e-6)
        self.assertLess(abs(tip[1] - (100 - make.ARROW_GAP / 2 ** 0.5)), 1e-6)
        self.assertGreater(tail[0], tip[0])
        self.assertLess(tail[1], tip[1])
        # Either order of the words.
        self.assertEqual(make.side_vector("right-top"), make.side_vector("top-right"))
        self.assertEqual(make.side_vector("end-bottom"), make.side_vector("bottom-right"))

    def test_from_a_point(self):
        tail, tip = make.arrow_points(RECT, {"from": [100, 110]}, SIZE)
        self.assertEqual(tail, (100.0, 110.0))
        self.assertEqual(tip, (200 - make.ARROW_GAP, 110.0))

    def test_point_is_mirrored_in_rtl(self):
        # Written for the left-to-right window: 100 px from its left is 100 px from its right.
        tail, tip = make.arrow_points((120, 100, 80, 20), {"from": [300, 110]}, SIZE, rtl=True)
        self.assertEqual(tail, (100.0, 110.0))

    def test_point_on_the_control_is_refused(self):
        with self.assertRaises(LookupError):
            make.arrow_points(RECT, {"from": [210, 105]}, SIZE)

    def test_shortened_to_stay_inside(self):
        tail, tip = make.arrow_points((30, 100, 80, 20), {"from": "left", "length": 200}, SIZE)
        self.assertGreaterEqual(tail[0], 4)
        self.assertEqual(tip[0], 30 - make.ARROW_GAP)

    def test_no_room_is_an_error_not_a_stub(self):
        with self.assertRaises(LookupError):
            make.arrow_points((10, 100, 80, 20), {"from": "left"}, SIZE)

    def test_unknown_side(self):
        with self.assertRaises(LookupError):
            make.side_vector("up")

    def test_length(self):
        tail, tip = make.arrow_points(RECT, {"from": "bottom", "length": 30}, SIZE)
        self.assertEqual(tail[1] - tip[1], 30)


class Headings(unittest.TestCase):
    def test_no_id(self):
        self.assertEqual(make.no_id("Proxy / Socks {#proxy}"), "Proxy / Socks")
        self.assertEqual(make.no_id("Proxy / Socks"), "Proxy / Socks")
        self.assertEqual(make.no_id("Start MDM with Windows {#launch-on-startup} "), "Start MDM with Windows")


class Crop(unittest.TestCase):
    CTRLS = [{"name": "Launch on startup", "type": "CheckBox", "rect": [60, 100, 200, 16]}]

    def test_around_with_a_margin(self):
        box = make.crop_box({"id": "t", "crop": {"around": ["Launch on startup"], "pad": 10}}, self.CTRLS, (430, 500))
        self.assertEqual(box, (50, 90, 220, 36))

    def test_full_width_band(self):
        box = make.crop_box({"id": "t", "crop": {"around": ["Launch on startup"], "pad": 10, "full_width": True}},
                            self.CTRLS, (430, 500))
        self.assertEqual(box, (0, 90, 430, 36))


class Colours(unittest.TestCase):
    def test_each_theme_keeps_its_contrast(self):
        light_bg, dark_bg = (255, 255, 255), (32, 32, 32)
        line, edge, text = make.ARROW["light"]
        self.assertGreaterEqual(contrast(line, light_bg), 4.5)
        self.assertGreaterEqual(contrast(text, line), 4.5)
        line, edge, text = make.ARROW["dark"]
        self.assertGreaterEqual(contrast(line, dark_bg), 4.5)
        self.assertGreaterEqual(contrast(text, line), 4.5)
        self.assertGreaterEqual(contrast(edge, line), 3)


@unittest.skipUnless(HAVE_PIL, "Pillow")
class Drawing(unittest.TestCase):
    def picture(self, mode: str, shot: dict, rtl: bool = False):
        from PIL import Image
        bg = (255, 255, 255) if mode == "light" else (32, 32, 32)
        img = Image.new("RGB", SIZE, bg)
        ctrls = [{"name": "Launch on startup", "type": "CheckBox", "rect": list(RECT)}]
        return make.annotate(img, {"id": "t", **shot}, ctrls, (0, 0, *SIZE), mode, rtl)

    def test_arrow_drawn_in_the_theme_colour(self):
        for mode in ("light", "dark"):
            img = self.picture(mode, {"arrow": [{"to": "Launch on startup", "from": "left"}]})
            # The shaft's middle, on the control's row, left of it.
            px = img.getpixel((200 - make.ARROW_GAP - make.ARROW_LEN // 2, 110))
            want = make.ARROW[mode][0]
            self.assertLess(max(abs(a - b) for a, b in zip(px, want[:3])), 24, (mode, px))
            # The control itself stays clear.
            self.assertEqual(img.getpixel((240, 110)), (255, 255, 255) if mode == "light" else (32, 32, 32))

    def test_rtl_arrow_on_the_other_side(self):
        img = self.picture("light", {"arrow": [{"to": "Launch on startup", "from": "start"}]}, rtl=True)
        right = img.getpixel((280 + make.ARROW_GAP + make.ARROW_LEN // 2, 110))
        left = img.getpixel((200 - make.ARROW_GAP - make.ARROW_LEN // 2, 110))
        self.assertNotEqual(right, (255, 255, 255))
        self.assertEqual(left, (255, 255, 255))

    def test_label_pill_at_the_tail(self):
        img = self.picture("light", {"arrow": [{"to": "Launch on startup", "from": "left", "label": "1"}]})
        tail_x = 200 - make.ARROW_GAP - make.ARROW_LEN
        # The pill sits beyond the tail, away from the control.
        px = img.getpixel((tail_x - 16, 104))
        self.assertLess(max(abs(a - b) for a, b in zip(px, make.ARROW["light"][0][:3])), 24, px)

    def test_bare_name_is_an_arrow_to_it(self):
        img = self.picture("light", {"arrow": ["Launch on startup"]})
        self.assertNotEqual(img.getpixel((200 - make.ARROW_GAP - make.ARROW_LEN // 2, 110)), (255, 255, 255))

    def test_missing_control_fails(self):
        with self.assertRaises(LookupError):
            self.picture("light", {"arrow": [{"to": "Nothing here"}]})


if __name__ == "__main__":
    unittest.main()
