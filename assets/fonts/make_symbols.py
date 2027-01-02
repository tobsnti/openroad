#!/usr/bin/env python3
"""Draws Openroad Symbols, the signs of the game's texts that the client's fonts lack.

Run: `python3 assets/fonts/make_symbols.py [folder]`   -> OpenroadSymbols-Regular.ttf
Needs fontTools. A second run gives the same bytes: commit script and font together.

IDEA. A sign is bars, rings and polygons laid over each other. The measures are those of
Arimo, the face of the interface: the same units, the same line, signs as high as its
capitals and about as heavy. So a star in a name is no bigger than the letters beside it,
and no line grows. The keys of `SIGNS` are the whole list; a test of the client
(client/src/assets/symbols.rs) reads them from this file, so keep other text here ASCII.
"""

import math
import sys
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

# Arimo's measures
EM, UP, DOWN, GAP = 2048, 1854, 434, 67
CAPITAL, SMALL = 1409, 1082
MIDDLE = CAPITAL / 2

THIN = 120  # outlines
STROKE = 150  # digits and syllables
DRAWN = 3_881_600_000  # a fixed date, so that the bytes do not change


def area(points):
    return sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))


def polygon(pen, points, hole=False):
    # solid parts run clockwise, holes the other way
    points = points if (area(points) < 0) != hole else points[::-1]
    points = [(round(x), round(y)) for x, y in points]
    pen.moveTo(points[0])
    for point in points[1:]:
        pen.lineTo(point)
    pen.closePath()


def oval(pen, x, y, rx, ry, hole=False):
    steps = range(0, 360, 45)
    steps = steps if hole else [-a for a in steps]
    turn = 22.5 if hole else -22.5
    reach = 1 / math.cos(math.radians(22.5))

    def at(angle, r=1.0):
        a = math.radians(angle)
        return round(x + rx * r * math.cos(a)), round(y + ry * r * math.sin(a))

    pen.moveTo(at(0))
    for a in steps:
        pen.qCurveTo(at(a + turn, reach), at(a + 2 * turn))
    pen.closePath()


def ring(pen, x, y, rx, ry, width):
    oval(pen, x, y, rx + width / 2, ry + width / 2)
    oval(pen, x, y, rx - width / 2, ry - width / 2, hole=True)


def line(pen, *points, width=STROKE):
    "A pen stroke through the points, with round corners"
    for (ax, ay), (bx, by) in zip(points, points[1:]):
        reach = width / 2 / math.hypot(bx - ax, by - ay)
        dx, dy = (ay - by) * reach, (bx - ax) * reach
        polygon(pen, [(ax + dx, ay + dy), (bx + dx, by + dy), (bx - dx, by - dy), (ax - dx, ay - dy)])
    for x, y in points[1:-1]:
        oval(pen, x, y, width / 2, width / 2)


def arc(x, y, r, start, end, steps=10):
    angles = (math.radians(start + (end - start) * i / steps) for i in range(steps + 1))
    return [(x + r * math.cos(a), y + r * math.sin(a)) for a in angles]


# ---------------------------------------------------------------- stars, diamond, circles

R = CAPITAL / (1 + math.cos(math.radians(36)))  # the points of the star touch line and capitals
WAIST = 0.45  # of R, where two points meet


def star_points(r):
    at = [(r if i % 2 == 0 else r * WAIST, math.radians(90 + 36 * i)) for i in range(10)]
    return [(800 + d * math.cos(a), CAPITAL - R + d * math.sin(a)) for d, a in at]


def star(pen):
    polygon(pen, star_points(R))


def empty_star(pen):
    star(pen)
    side = math.sqrt(1 + WAIST**2 - 2 * WAIST * math.cos(math.radians(36)))
    edge = R * WAIST * math.sin(math.radians(36)) / side  # from the centre to an edge
    polygon(pen, star_points(R * (1 - THIN / edge)), hole=True)


def diamond(pen):
    def square(r, hole=False):
        polygon(pen, [(780, MIDDLE + r), (780 + r, MIDDLE), (780, MIDDLE - r), (780 - r, MIDDLE)], hole)

    square(MIDDLE)
    square(MIDDLE - THIN * math.sqrt(2), hole=True)
    square(MIDDLE * 0.45)


def circled(*strokes):
    def draw(pen):
        ring(pen, 860, MIDDLE, 745, 745, 110)
        for stroke in strokes:
            line(pen, *stroke, width=140)

    return draw


ONE = [(690, 960), (900, 1100), (900, 290)]
TWO = [*arc(860, 890, 200, 165, -35), (650, 360), (1100, 360)]
THREE_TOP = [*arc(850, 905, 185, 150, -90), (790, 720)]
THREE_LOW = [(790, 720), *arc(850, 515, 205, 90, -150)]
FOUR = [(960, 290), (960, 1080), (620, 540), (1120, 540)]

# ---------------------------------------------------------------- syllables

# the vowels at the right: a stem with a tick after it, two stems with a tick before them
A = ([(1330, 1560), (1330, -150)], [(1330, 760), (1740, 760)])
E = ([(1230, 1500), (1230, -80)], [(1600, 1560), (1600, -150)], [(930, 850), (1230, 850)])
E_HIGH = ([(1230, 1540), (1230, 770)], [(1580, 1560), (1580, 750)], [(900, 1170), (1230, 1170)])


def syllable(*strokes, rings=()):
    def draw(pen):
        for stroke in strokes:
            line(pen, *stroke)
        for x, y, rx, ry in rings:
            ring(pen, x, y, rx, ry, STROKE)

    return draw


GA = syllable([(180, 1330), (850, 1330), (770, 880), (520, 500), (160, 230)], *A)
SA = syllable([(560, 1420), (500, 850), (120, 260)], [(520, 950), (930, 320)], *A)
YONG = syllable(
    [(700, 920), (700, 620)],
    [(1180, 920), (1180, 620)],
    [(120, 620), (1760, 620)],
    rings=[(940, 1260, 430, 260), (940, 140, 430, 230)],
)
NEUNG = syllable(
    [(430, 1540), (430, 1090), (1500, 1090)],
    [(120, 770), (1760, 770)],
    rings=[(940, 210, 450, 280)],
)
RE = syllable([(190, 1350), (770, 1350), (770, 850), (200, 850), (200, 300), (870, 300)], *E)
BEL = syllable(
    [(230, 1540), (230, 870), (740, 870), (740, 1540)],
    [(230, 1210), (740, 1210)],
    *E_HIGH,
    [(420, 560), (1580, 560), (1580, 240), (430, 240), (430, -90), (1640, -90)],
)

# sign -> (name, width, drawing)
SIGNS = {
    "★": ("star", 1600, star),
    "☆": ("emptystar", 1600, empty_star),
    "◈": ("diamond", 1560, diamond),
    "①": ("circledone", 1720, circled(ONE)),
    "②": ("circledtwo", 1720, circled(TWO)),
    "③": ("circledthree", 1720, circled(THREE_TOP, THREE_LOW)),
    "④": ("circledfour", 1720, circled(FOUR)),
    # one phrase the English item texts still carry in Korean
    "가": ("ga", 1884, GA),
    "능": ("neung", 1884, NEUNG),
    "레": ("re", 1884, RE),
    "벨": ("bel", 1884, BEL),
    "사": ("sa", 1884, SA),
    "용": ("yong", 1884, YONG),
}


def missing(pen):
    polygon(pen, [(150, 0), (150, CAPITAL), (1050, CAPITAL), (1050, 0)])
    polygon(pen, [(270, 120), (270, CAPITAL - 120), (930, CAPITAL - 120), (930, 120)], hole=True)


def build(file):
    glyphs = {".notdef": (1200, missing)}
    glyphs.update({name: (width, draw) for name, width, draw in SIGNS.values()})
    outlines = {}
    for name, (_, draw) in glyphs.items():
        pen = TTGlyphPen(None)
        draw(pen)
        outlines[name] = pen.glyph()
    font = FontBuilder(EM, isTTF=True)
    font.setupGlyphOrder(list(glyphs))
    font.setupCharacterMap({ord(sign): name for sign, (name, _, _) in SIGNS.items()})
    font.setupGlyf(outlines)
    font.setupHorizontalMetrics(
        {name: (width, outlines[name].xMin) for name, (width, _) in glyphs.items()}
    )
    font.setupHorizontalHeader(ascent=UP, descent=-DOWN, lineGap=GAP)
    font.setupNameTable(
        dict(
            familyName="Openroad Symbols",
            styleName="Regular",
            fullName="Openroad Symbols",
            psName="OpenroadSymbols-Regular",
            uniqueFontIdentifier="Openroad Symbols 1.000",
            version="Version 1.000",
            copyright="Copyright 2027 The OpenRoad Authors",
            licenseDescription="GPL-3.0-or-later",
            licenseInfoURL="https://www.gnu.org/licenses/gpl-3.0.html",
        )
    )
    font.setupOS2(
        version=4,
        sTypoAscender=UP,
        sTypoDescender=-DOWN,
        sTypoLineGap=GAP,
        usWinAscent=UP,
        usWinDescent=DOWN,
        sxHeight=SMALL,
        sCapHeight=CAPITAL,
        fsType=0,
        fsSelection=0x40 | 0x80,
    )
    font.setupPost()
    font.font["head"].created = font.font["head"].modified = DRAWN
    font.font.recalcTimestamp = False
    font.save(file)


if __name__ == "__main__":
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    build(folder / "OpenroadSymbols-Regular.ttf")
