import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from PIL import Image


class FractionalBoxGeometry(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        page = Path(__file__).with_name("fractional-box-geometry.html").resolve()
        expression = """(() => Array.from(document.querySelectorAll('[id], .box, img')).map(e => {
            const r = e.getBoundingClientRect(), range = document.createRange();
            range.selectNodeContents(e);
            return [e.id || e.parentElement.id + '-child', {
                rect: [r.x, r.y, r.width, r.height], width: getComputedStyle(e).width,
                integers: [e.offsetWidth, e.offsetHeight, e.clientWidth, e.clientHeight, e.scrollWidth, e.scrollHeight],
                lines: Array.from(range.getClientRects(), r => [r.x, r.y, r.width, r.height])
            }];
        }))()"""
        with tempfile.TemporaryDirectory() as work:
            screenshot = Path(work) / "screen.png"
            result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet",
                                     "--eval", expression, "--screenshot", str(screenshot)], capture_output=True,
                                    text=True, check=True)
            cls.boxes = dict(json.loads(result.stdout)["evaluation"])
            cls.image = Image.open(screenshot).convert("RGB")

    def test_boxes(self):
        for key, expected in [
            ("a", [3.5, 3.40625, 20.484375, 11.5]), ("b", [34.484375, 3.40625, 20.484375, 11.5]),
            ("block-child", [4.40625, 34.390625, 20.484375, 11.5]),
            ("flex-child", [44.15625, 55.5, 20.484375, 11.5]),
            ("grid-child", [37.734375, 78.390625, 33.328125, 11.5]),
        ]:
            with self.subTest(key=key):
                self.assertEqual(self.boxes[key]["rect"], expected)
        self.assertEqual(self.boxes["a"]["width"], "20.4844px")
        self.assertEqual(self.boxes["title"]["width"], "446.297px")
        self.assertEqual(self.boxes["b"]["integers"], [20, 12, 18, 10, 18, 10])
        self.assertEqual(self.boxes["scroll"]["integers"], [20, 12, 20, 12, 31, 12])

    def test_fractional_text_boxes(self):
        for key, x, width in [("title", 136.84375, 446.296875), ("anonymous", 96.78125, 1086.4375),
                              ("absolute", 64, 1102.34375), ("caption", 71.40625, 257.046875)]:
            with self.subTest(key=key):
                lines = self.boxes[key]["lines"]
                self.assertEqual(len(lines), 1)
                self.assertEqual([lines[0][0], lines[0][2]], [x, width])
        self.assertEqual(self.boxes["caption"]["lines"][0][1], 421.40625)

    def test_flex_distribution(self):
        for key, x, width in [("first", 4.40625, 33.328125), ("middle", 37.734375, 33.34375),
                              ("last", 71.078125, 33.328125)]:
            with self.subTest(key=key):
                rect = self.boxes[key]["rect"]
                self.assertEqual((rect[0], rect[2]), (x, width))

    def test_fractional_alignment_fills_the_container(self):
        for key, axis, extent, size in [("spaces", 0, 2, 40.6875), ("lines", 1, 3, 40.6875),
                                        ("stretch", 1, 3, 40.09375)]:
            with self.subTest(key=key):
                parent = self.boxes[key]["rect"]
                last = self.boxes[key + "-last"]["rect"]
                self.assertEqual(parent[extent], size)
                self.assertEqual(last[axis] + last[extent], parent[axis] + parent[extent])

    def test_tile(self):
        x, _, width, _ = self.boxes["tile"]["rect"]
        self.assertEqual((x, width), (575.375, 85.4375))

    def test_pixel_edges(self):
        for left, right, y in [(4, 24, 6), (34, 55, 6), (38, 71, 79)]:
            expected = [(255, 255, 255), (0, 0, 255)] + [(255, 0, 0)] * (right - left - 2)
            expected += [(0, 0, 255), (255, 255, 255)]
            self.assertEqual([self.image.getpixel((x, y)) for x in range(left - 1, right + 1)], expected)
        self.assertEqual([self.image.getpixel((x, 133)) for x in range(3, 25)],
                         [(255, 255, 255)] + [(0, 255, 0)] * 20 + [(255, 255, 255)])


if __name__ == "__main__":
    unittest.main()
