#!/usr/bin/env python3
"""Generate rectangle.ttf, the font used by the local font fixtures.

The font has 1000 units per em, a 1000-unit "A" drawn as one 800 x 700
rectangle, and a 200-unit space. With font-size 32px, "AAAA" is 128px wide,
which local-font-readiness.html checks. It is original work under the
repository license.

Requires fontTools (https://github.com/fonttools/fonttools):

    python3 make-rectangle-ttf.py rectangle.ttf

The output is deterministic: the head table dates are fixed, so running the
script again reproduces the committed file byte for byte. The committed file
was written with fontTools 4.67.0; other fontTools versions may order or pad
tables differently.
"""
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

# 2026-11-27 00:00:00 UTC in seconds since 1904-01-01, the epoch of the
# OpenType head table.
TIMESTAMP = 3878582400


def rectangle_glyph():
    pen = TTGlyphPen(None)
    pen.moveTo((100, 0))
    pen.lineTo((100, 700))
    pen.lineTo((900, 700))
    pen.lineTo((900, 0))
    pen.closePath()
    return pen.glyph()


def build(path):
    fb = FontBuilder(unitsPerEm=1000, isTTF=True)
    fb.setupGlyphOrder([".notdef", "space", "A"])
    fb.setupCharacterMap({0x20: "space", 0x41: "A"})
    empty = TTGlyphPen(None).glyph()
    fb.setupGlyf({".notdef": empty, "space": empty, "A": rectangle_glyph()})
    fb.setupHorizontalMetrics({".notdef": (1000, 0), "space": (200, 0), "A": (1000, 100)})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({
        "familyName": "Rectangle Fixture",
        "styleName": "Regular",
        "uniqueFontIdentifier": "Rectangle Fixture Regular",
        "fullName": "Rectangle Fixture",
        "psName": "RectangleFixture-Regular",
        "copyright": "Copyright 2026 the Obscura contributors.",
        "licenseDescription": "Licensed under the Apache License, Version 2.0.",
        "licenseInfoURL": "https://www.apache.org/licenses/LICENSE-2.0",
    })
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200, fsType=0)
    fb.setupPost()
    fb.updateHead(created=TIMESTAMP, modified=TIMESTAMP)
    fb.font.recalcTimestamp = False
    fb.save(path)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: make-rectangle-ttf.py OUTPUT.ttf")
    build(sys.argv[1])
