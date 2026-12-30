#!/usr/bin/env python3
"""Openroad Caravan, the title face of the OpenRoad films, drawn from scratch as code.

Run: `python3 tools/film_font/openroad_caravan.py [folder]`   -> OpenroadCaravan-Regular.ttf
Needs fontTools and numpy.

IDEA. A letter is a few strokes of a broad pen: stems with wedge serifs, bowls, arms and
legs, each a closed outline between smooth curves (`path`, after Hobby's METAFONT). The
functions `g_A` to `g_Z` put those parts together and `union` melts them into one clean
outline. All sizes come from a `Cut`, so the small capitals behind a to z are the same
drawings with sturdier strokes, not shrunken capitals. Nobody sets a distance by hand
either: `fit` measures the white between every two letters and makes it look equal.

Units: 1000 per em, y grows upwards, solid shapes run counterclockwise, angles in degrees.
"""

import cmath
import math
import sys
from dataclasses import dataclass, replace
from pathlib import Path

import numpy as np
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

# ---------------------------------------------------------------- curves

R5, S2 = math.sqrt(5), math.sqrt(2)


def _reach(a, b):
    "Length of a control arm after Hobby (METAFONT), a and b are the angles against the chord"
    n = 2 + S2 * (math.sin(a) - math.sin(b) / 16) * (math.sin(b) - math.sin(a) / 16) * (
        math.cos(a) - math.cos(b)
    )
    return min(
        4 / 3, max(0.05, n / (3 * (1 + (R5 - 1) / 2 * math.cos(a) + (3 - R5) / 2 * math.cos(b))))
    )


def _turn(x):
    return (x + math.pi) % (2 * math.pi) - math.pi


def curve(p, q, out=None, into=None, tight=1.0):
    "Cubic from p to q that leaves in direction `out` and arrives in `into`, or a straight line"
    d = q - p
    if (out is None and into is None) or abs(d) < 1e-9:
        return np.array([p, p + d / 3, p + 2 * d / 3, q])
    c = cmath.phase(d)
    a = _turn(math.radians(out) - c) if out is not None else None
    b = _turn(c - math.radians(into)) if into is not None else None
    a, b = (b if a is None else a), (a if b is None else b)
    return np.array(
        [
            p,
            p + d * cmath.exp(1j * a) * _reach(a, b) / tight,
            q - d * cmath.exp(-1j * b) * _reach(b, a) / tight,
            q,
        ]
    )


def path(*knots, tight=1.0):
    """Closed outline. A knot is (x, y) for a corner, (x, y, d) for a smooth point with direction d,
    (x, y, into, out) for a corner between curves; `None` leaves that side straight, or round if the
    other end of the piece has a direction. A fifth value is the tension of the piece from there on."""
    z = [complex(k[0], k[1]) for k in knots]
    into = [k[2] if len(k) > 2 else None for k in knots]
    out = [(k[3] if len(k) > 3 else k[2]) if len(k) > 2 else None for k in knots]
    t = [k[4] if len(k) > 4 else tight for k in knots]
    n = len(z)
    return [
        curve(z[i], z[(i + 1) % n], out[i], into[(i + 1) % n], t[i])
        for i in range(n)
        if abs(z[(i + 1) % n] - z[i]) > 1e-6
    ]


def back(c):
    return [s[::-1] for s in c[::-1]]


def area(c):
    p = np.concatenate([bez(s, np.linspace(0, 1, 9)[:-1]) for s in c])
    q = np.roll(p, -1)
    return float((p.real * q.imag - q.real * p.imag).sum() / 2)


def solid(c):
    return c if area(c) > 0 else back(c)


def shape(*knots):
    "One solid part of a letter, see `path`"
    return [solid(path(*knots))]


def hole(c):
    return back(solid(c))


def move(c, dx=0, dy=0, sx=1.0, sy=1.0, slant=0.0):
    r = [((s.real * sx + s.imag * slant + dx) + 1j * (s.imag * sy + dy)) for s in c]
    return back(r) if sx * sy < 0 else r


def flip(c, x):
    return move(c, 2 * x, 0, -1, 1)


def turn(c, x, y):
    return move(c, 2 * x, 2 * y, -1, -1)


def bez(s, t):
    t = np.asarray(t, float)
    u = 1 - t
    return u * u * u * s[0] + 3 * u * u * t * s[1] + 3 * u * t * t * s[2] + t * t * t * s[3]


def tangent(s, t):
    u = 1 - t
    d = 3 * (u * u * (s[1] - s[0]) + 2 * u * t * (s[2] - s[1]) + t * t * (s[3] - s[2]))
    return d if abs(d) > 1e-9 else s[3] - s[0]


def part(s, a, b):
    "The piece of a cubic between the parameters a and b"

    def cut(s, t):
        p, q, r = s[0] + (s[1] - s[0]) * t, s[1] + (s[2] - s[1]) * t, s[2] + (s[3] - s[2]) * t
        x, y = p + (q - p) * t, q + (r - q) * t
        m = x + (y - x) * t
        return np.array([s[0], p, x, m]), np.array([m, y, r, s[3]])

    if b < 1:
        s = cut(s, b)[0]
    return cut(s, a / b)[1] if a > 0 else s


# ---------------------------------------------------------------- melting


def _straight(s):
    return abs(((s[1] - s[0]) * (s[3] - s[0]).conjugate()).imag) + abs(
        ((s[2] - s[0]) * (s[3] - s[0]).conjugate()).imag
    ) < 1e-6 * max(1, abs(s[3] - s[0]) ** 2)


def _meet(a, b, pa, pb):
    "Parameters where two cubics cross: found on polygons, then sharpened with Newton steps"
    p, r, q, s = pa[:-1, None], np.diff(pa)[:, None], pb[None, :-1], np.diff(pb)[None]
    den = (r.conj() * s).imag
    ok = np.abs(den) > 1e-12
    den = np.where(ok, den, 1)
    t = ((q - p).conj() * s).imag / den
    u = ((q - p).conj() * r).imag / den
    e = 1e-3
    hits = []
    for i, j in zip(*np.nonzero(ok & (t > -e) & (t < 1 + e) & (u > -e) & (u < 1 + e))):
        x, y = (i + t[i, j]) / (len(pa) - 1), (j + u[i, j]) / (len(pb) - 1)
        for _ in range(6):
            f = bez(a, x) - bez(b, y)
            da, db = tangent(a, x), -tangent(b, y)
            det = (da.conjugate() * db).imag
            if abs(det) < 1e-9 or abs(f) < 1e-9:
                break
            x, y = x + (-(f.conjugate() * db).imag) / det, y + (-(da.conjugate() * f).imag) / det
        x, y = min(1, max(0, x)), min(1, max(0, y))
        if abs(bez(a, x) - bez(b, y)) < 0.02 and not any(
            abs(x - h[0]) < 1e-4 and abs(y - h[1]) < 1e-4 for h in hits
        ):
            hits.append((x, y))
    return hits


def union(shapes, speck=6.0):
    "One outline out of many: splits all curves where they cross and keeps the pieces on the rim"
    segs = [s for c in shapes for s in c]
    T = np.linspace(0, 1, 129)
    poly = [bez(s, np.linspace(0, 1, 2 if _straight(s) else 25)) for s in segs]
    cuts = [{0.0: s[0], 1.0: s[3]} for s in segs]
    lo = np.array([(p.real.min(), p.imag.min()) for p in poly]) - 0.02
    hi = np.array([(p.real.max(), p.imag.max()) for p in poly]) + 0.02

    def split(i, t, z):
        for k in cuts[i]:
            if (
                abs(k - t) * max(1.0, abs(segs[i][3] - segs[i][0])) < 0.05
                or abs(cuts[i][k] - z) < 0.02
            ):
                return cuts[i][k]
        cuts[i][t] = z
        return z

    for i, j in zip(
        *np.nonzero(np.triu(((lo[:, None] <= hi[None]) & (hi[:, None] >= lo[None])).all(2), 1))
    ):
        for x, y in _meet(segs[i], segs[j], poly[i], poly[j]):
            z = split(i, x, bez(segs[i], x))
            split(j, y, z)
    ends = np.array(list({(round(s[0].real, 3), round(s[0].imag, 3)): s[0] for s in segs}.values()))
    at = np.stack([ends.real, ends.imag], 1)
    for i, s in enumerate(segs):  # corners that lie on another edge
        fine = bez(s, T)
        for z in ends[((at >= lo[i]) & (at <= hi[i])).all(1)]:
            far = np.abs(fine - z)
            t = T[np.argmin(far)]
            if far.min() > 6:
                continue
            for _ in range(5):
                d = tangent(s, t)
                t = min(1, max(0, t + ((z - bez(s, t)) * d.conjugate()).real / abs(d) ** 2))
            if 0 < t < 1 and abs(bez(s, t) - z) < 0.02:
                split(i, t, z)
    pieces = []
    for i, s in enumerate(segs):
        k = sorted(cuts[i])
        for a, b in zip(k, k[1:]):
            q = part(s, a, b).copy()
            q[0], q[3] = cuts[i][a], cuts[i][b]
            if abs(q[3] - q[0]) > 0.02 or abs(q[1] - q[0]) > 0.02:
                pieces.append((q, i, a, b))
    edge = np.concatenate(
        [
            np.stack([p[:-1], p[1:]], 1)
            for p in (bez(s, np.linspace(0, 1, 2 if _straight(s) else 65)) for s in segs)
        ]
    )

    def winding(z):
        a, b = edge[:, 0][None], edge[:, 1][None]
        z = z[:, None]
        side = ((b - a).conj() * (z - a)).imag
        return ((a.imag <= z.imag) & (b.imag > z.imag) & (side > 0)).sum(1) - (
            (b.imag <= z.imag) & (a.imag > z.imag) & (side < 0)
        ).sum(1)

    mid = np.array([bez(p[0], 0.5) for p in pieces])
    nor = np.array([1j * tangent(p[0], 0.5) / abs(tangent(p[0], 0.5)) for p in pieces])
    left, right = winding(mid + 0.15 * nor) != 0, winding(mid - 0.15 * nor) != 0
    kept, seen = [], []
    for (q, i, a, b), m, l, r in zip(pieces, mid, left, right):
        if l == r:
            continue
        q = q if l else q[::-1]
        a, b = (a, b) if l else (b, a)
        if any(abs(m - n) < 0.05 and abs(q[0] - w[0]) < 0.05 for n, w in seen):
            continue
        seen.append((m, q))
        kept.append([q, i, a, b])
    result = []
    while kept:
        run = [kept.pop(0)]
        while abs(run[-1][0][3] - run[0][0][0]) > 0.06:
            e = run[-1][0]
            d = tangent(e, 1.0)
            near = [k for k in kept if abs(k[0][0] - e[3]) < 0.06]
            if not near:
                raise ValueError(f"outline does not close at {e[3]:.1f}")
            nxt = min(near, key=lambda k: _turn(cmath.phase(tangent(k[0], 0.0)) - cmath.phase(d)))
            kept = [k for k in kept if k is not nxt]
            run.append(nxt)
        joined = []
        for q, i, a, b in run:
            if joined and joined[-1][1] == i and abs(joined[-1][3] - a) < 1e-9:
                joined[-1] = [
                    part(segs[i], min(joined[-1][2], b), max(joined[-1][2], b))[
                        :: 1 if b > a else -1
                    ],
                    i,
                    joined[-1][2],
                    b,
                ]
            else:
                joined.append([q, i, a, b])
        c = [j[0] for j in joined]
        for k in range(len(c)):
            c[k] = c[k].copy()
            c[k][0] = c[k - 1][3]
        if abs(area(c)) > speck:
            result.append(c)
    return result


# ---------------------------------------------------------------- the pen


@dataclass
class Cut:
    "Measures of one weight and size"

    H: float = 700  # height of the letters
    V: float = 98  # heavy stroke
    F: float = 40  # fine stroke
    s: float = 56  # reach of a serif
    k: float = 78  # height of its bracket
    tip: float = 10  # thickness of its tip
    o: float = 12  # overshoot of round letters
    w: float = 1.0  # width of the letters
    lean: float = 16  # tilt of the counters, degrees
    waist: float = 4  # stems draw in by this much at the middle
    swash: bool = False  # S, K, R and Q swing out

    @property
    def u(self):
        return self.H * self.w


def deg(dy, dx):
    return math.degrees(math.atan2(dy, dx))


def cross(p, a, q, b):
    "Where the line through p in direction a meets the line through q in direction b"
    p, q, d, e = (
        complex(*p),
        complex(*q),
        cmath.exp(1j * math.radians(a)),
        cmath.exp(1j * math.radians(b)),
    )
    z = p + d * ((q - p).conjugate() * e).imag / (d.conjugate() * e).imag
    return z.real, z.imag


def crown(c, l, r, y, a, b, left, right, fall=None):
    """Head of a stroke between its edges at x = l and x = r, which rise in the directions a and b.
    `left` and `right` are the serifs in parts of c.s"""
    k, t, s = c.k, c.tip, c.s
    f = (0.02 * c.H if fall is None else fall) if left else 0
    q = []
    if right:
        q += [
            (r - k / math.tan(math.radians(b)), y - k, b),
            (r + right * s - 0.5 * t, y - t, 9, None),
            (r + right * s, y),
        ]
    elif left:  # level from the middle on, where a bowl or an arm starts
        q += [(r, y, b, None), ((l + r) / 2, y)]
    else:
        q += [(r, y, b, None)]
    if left:
        q += [
            (l - left * s, y - f, None if right else 188, None),
            (l - left * s + 0.5 * t, y - f - t, None, -9),
            (l - (k + f) / math.tan(math.radians(a)), y - k - f, a + 180),
        ]
    else:
        q += [(l, y, None, a + 180)]
    return q


def base(c, l, r, y, a, b, left, right, cup=5.0):
    "Foot of a stroke, the counterpart of `crown`"
    k, t, s = c.k, c.tip, c.s
    g = cup if left and right else None
    q = []
    if left:
        q += [
            (l + k / math.tan(math.radians(a)), y + k, a + 180),
            (l - left * s + 0.5 * t, y + t, 189, None),
            (l - left * s, y, None, g),
        ]
    else:
        q += [(l, y, a + 180, None)]
    if right:
        q += [
            (r + right * s, y, -g if g else None, None),
            (r + right * s - 0.5 * t, y + t, None, 171),
            (r + k / math.tan(math.radians(b)), y + k, b),
        ]
    else:
        q += [(r, y, None, b)]
    return q


def stem(c, x0, x1, y0, y1, w0, w1=None, foot=(1, 1), head=(1, 1), fall=None):
    """Upright or slanting stroke: left edge from (x0, y0) to (x1, y1), w0 wide at the foot and w1
    at the head. `foot` and `head` give the serifs left and right in parts of c.s, 0 is a plain end; a
    function as `head` gets the right edge as x(y) and returns knots of its own"""
    w1 = w0 if w1 is None else w1
    h = y1 - y0
    m = (y0 + y1) / 2
    i = c.waist * min(1, h / c.H)
    left, right = (
        lambda y: x0 + (x1 - x0) * (y - y0) / h,
        lambda y: x0 + w0 + (x1 + w1 - x0 - w0) * (y - y0) / h,
    )
    a, b = deg(h, x1 - x0), deg(h, x1 + w1 - x0 - w0)
    top = head(right) if callable(head) else crown(c, x1, x1 + w1, y1, a, b, *head, fall)
    long = h > 2.5 * c.k
    near, far = [(right(m) - i, m, b)] * long, [(left(m) + i, m, a + 180)] * long
    return shape(*base(c, x0, x0 + w0, y0, a, b, *foot), *near, *top, *far)


def bar(x0, x1, y, th):
    return [path((x0, y - th / 2), (x1, y - th / 2), (x1, y + th / 2), (x0, y + th / 2))]


def arm(c, x0, x1, y, beak, th=None):
    "Fine stroke to the right along the top edge y, the wedge at its end hangs down by `beak`"
    th = th or c.F
    b = 0.62 * beak
    t = c.tip
    return shape(
        (x0, y - th),
        (x1 - b, y - th, 0),
        (x1 - 0.16 * beak, y - beak, -72, None),
        (x1 - 0.16 * beak + 0.8 * t, y - beak + 0.2 * t, None, 82),
        (x1 + 0.10 * beak, y + 0.05 * beak, 74, 188),
        (x1 - 1.5 * b, y, 180, None),
        (x0, y),
    )


def ledge(c, x0, x1, y, beak, th=None):
    "Fine stroke to the right along the bottom edge y, the wedge at its end rises by `beak`"
    th = th or c.F
    b = 0.70 * beak
    t = c.tip
    return shape(
        (x0, y),
        (x1 - 1.4 * b, y, 0),
        (x1 - 0.02 * beak, y - 0.04 * beak, -4, 66),
        (x1 + 0.30 * beak, y + beak, 72, None),
        (x1 + 0.30 * beak - 0.8 * t, y + beak - 0.1 * t, None, 246),
        (x1 - b, y + th, 180),
        (x0, y + th),
    )


def tongue(c, x0, x1, y, beak, th=None):
    "Fine stroke to the right around the middle y with a small wedge up and down"
    th = th or c.F
    b = 0.75 * beak
    t = c.tip
    d = 0.16 * beak
    return shape(
        (x0, y - th / 2),
        (x1 - b, y - th / 2, 0),
        (x1 - d, y - beak, -68, None),
        (x1 - d + 0.8 * t, y - beak, None, 84),
        (x1 + d, y + beak, 84, None),
        (x1 + d - 0.8 * t, y + beak, None, 248),
        (x1 - b, y + th / 2, 180),
        (x0, y + th / 2),
    )


def oval(x, y, a, b, lean=0.0, tight=1.0):
    r = cmath.exp(1j * math.radians(lean))
    z = [complex(x, y) + r * e for e in (a, 1j * b, -a, -1j * b)]
    return path(*[(p.real, p.imag, d + lean) for p, d in zip(z, (90, 180, 270, 0))], tight=tight)


def ring(c, x0, x1, y0, y1, heavy, fine, lean=None, tight=1.0):
    "Round letter: upright outer oval, tilted counter"
    f = math.radians(c.lean if lean is None else lean)
    x, y = (x0 + x1) / 2, (y0 + y1) / 2
    ex, ey = (x1 - x0) / 2 - heavy, (y1 - y0) / 2 - fine
    p, q = math.cos(f) ** 2, math.sin(f) ** 2
    a, b = (
        math.sqrt((ex * ex * p - ey * ey * q) / (p - q)),
        math.sqrt((ey * ey * p - ex * ex * q) / (p - q)),
    )
    return [
        solid(oval(x, y, (x1 - x0) / 2, (y1 - y0) / 2, 0, tight)),
        hole(oval(x, y, a, b, math.degrees(f), tight)),
    ]


def bowl(c, x0, x1, y0, y1, heavy, low, high, run=0.46, tilt=0.035):
    "Belly on the right of a stem, `low` and `high` are the strokes that lead back to it"
    w, h = x1 - x0, y1 - y0
    xm, m = x0 + run * w, (y0 + y1) / 2
    return [
        solid(path((x0, y0), (xm, y0, 0), (x1, m, 90), (xm, y1, 180), (x0, y1))),
        hole(
            path(
                (x0, y0 + low),
                (xm + tilt * w, y0 + low, 0),
                (x1 - heavy, m - tilt * h, 90),
                (xm - tilt * w, y1 - high, 180),
                (x0, y1 - high),
            )
        ),
    ]


def dot(c, x, y, r):
    "The point of the pen: a lozenge with hollow sides"
    k = 12
    return shape(
        (x + r, y, 90 + 45 + k, 135 - k),
        (x, y + 1.12 * r, 135 + k, 225 - k),
        (x - r, y, 225 + k, 315 - k),
        (x, y - 1.12 * r, 315 + k, 45 - k),
    )


def leg(c, p, q, x1, w):
    "Slanting leg of K and R: its top from p to q lies hidden in the letter, its toe runs out"
    H, u, t = c.H, c.u, c.tip
    a = deg(0.02 * H - p[1], x1 - 0.55 * w - p[0])
    e, low = (
        ((x1 + 0.46 * u, -0.120 * H, 24), (x1 + 0.32 * w, -0.150 * H, -8))
        if c.swash
        else ((x1 + 0.14 * u, 0.012 * H, 20), (x1 - 0.12 * w, -0.014 * H, -6))
    )
    return shape(
        (*p, None, a - 5),
        low,
        (*e, None),
        (e[0] - 0.4 * t, e[1] + 0.7 * t, None, 180 + 0.7 * e[2]),
        (*q, 185 + a, None),
    )


def peak(c, right, x, y, b):
    "Pointed head of a heavy stroke: its right edge runs over a shoulder into the point (x, y)"
    return [(right(y - 0.15 * c.H), y - 0.15 * c.H, b), (x, y, 153, None)]


# ---------------------------------------------------------------- capitals


def g_A(c):
    W, H, V, F = 0.98 * c.u, c.H, c.V, c.F
    v, f = 1.13 * V, 1.14 * F
    x, y = 0.455 * W - 0.5 * v, 1.04 * H
    heavy = stem(
        c,
        W - v,
        x,
        0,
        y,
        v,
        1.12 * v,
        foot=(0.8, 0.9),
        head=lambda r: peak(c, r, x, y, deg(y, x + 1.12 * v - W)),
    )
    fine = stem(
        c, 0, x, 0, y, f, foot=(0.95, 0.9), head=lambda r: [(r(0.965 * y), 0.965 * y), (x, y)]
    )
    h = 0.335 * H
    return heavy + fine + bar(0.6 * f + x * h / y, W - v + (x - W + v) * h / y + 12, h, 0.95 * F)


def g_B(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    return (
        stem(c, 0, 0, 0, H, V, foot=(1, 0), head=(1, 0))
        + bowl(c, 0.5 * V, 0.60 * u, 0.515 * H, H, 1.0 * V, F, F, 0.50)
        + bowl(c, 0.5 * V, 0.68 * u, 0, 0.515 * H + F - 2, 1.08 * V, F, F, 0.48)
    )


def g_C(c):
    W, H, V, F, o, t = 0.92 * c.u, c.H, 1.06 * c.V, c.F, c.o, c.tip
    return shape(
        (0.94 * W, 0.955 * H, None, 160),
        (0.55 * W, H + o, 180),
        (0, 0.5 * H, 270),
        (0.56 * W, -o, 0),
        (W, 0.185 * H, 52, None),
        (W - 0.7 * t, 0.185 * H + 0.5 * t, None, 226),
        (0.60 * W, -o + 1.35 * F, 180),
        (V, 0.53 * H, 90),
        (0.52 * W, H + o - F, 0),
        (0.925 * W, 0.72 * H, -62, None),
        (0.925 * W + t, 0.72 * H, None, 88),
    )


def g_D(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    return stem(c, 0, 0, 0, H, V, foot=(1, 0), head=(1, 0)) + bowl(
        c, 0.5 * V, 0.98 * u, 0, H, 1.08 * V, F, F, 0.42
    )


def g_E(c):
    H, V, u = c.H, c.V, c.u
    return (
        stem(c, 0, 0, 0, H, V, foot=(1, 0), head=(1, 0))
        + arm(c, 0.5 * V, 0.57 * u, H, 0.21 * H)
        + tongue(c, 0.5 * V, 0.475 * u, 0.53 * H, 0.095 * H)
        + ledge(c, 0.5 * V, 0.59 * u, 0, 0.23 * H)
    )


def g_F(c):
    H, V, u = c.H, c.V, c.u
    return (
        stem(c, 0, 0, 0, H, V, foot=(1, 1), head=(1, 0))
        + arm(c, 0.5 * V, 0.56 * u, H, 0.22 * H)
        + tongue(c, 0.5 * V, 0.455 * u, 0.50 * H, 0.095 * H)
    )


def g_G(c):
    W, H, V, F, o, t = 0.92 * c.u, c.H, 1.06 * c.V, c.F, c.o, c.tip
    r, l = 0.98 * W, 0.98 * W - c.V
    return shape(
        (0.94 * W, 0.955 * H, None, 160),
        (0.55 * W, H + o, 180),
        (0, 0.5 * H, 270),
        (0.56 * W, -o, 0),
        (r, 0.060 * H, 21, None),
        *crown(c, l, r, 0.41 * H, 90, 90, 1, 0.8),
        (l, 0.115 * H, None, 212),
        (0.60 * W, -o + 1.2 * F, 180),
        (V, 0.53 * H, 90),
        (0.52 * W, H + o - F, 0),
        (0.925 * W, 0.72 * H, -62, None),
        (0.925 * W + t, 0.72 * H, None, 88),
    )


def g_H(c):
    W, H, V, F = 0.84 * c.u, c.H, c.V, c.F
    return (
        stem(c, 0, 0, 0, H, V)
        + stem(c, W - V, W - V, 0, H, V)
        + bar(0.5 * V, W - 0.5 * V, 0.52 * H, F)
    )


def g_I(c):
    return stem(c, 0, 0, 0, c.H, c.V)


def g_J(c):
    H, V, t = c.H, c.V, c.tip
    return shape(
        (0, 0.10 * H, 270),
        (-0.24 * H, -0.155 * H, 200, None),
        (-0.24 * H + 0.4 * t, -0.155 * H - 0.9 * t, None, 10),
        (V, 0.10 * H, 90),
        (V - c.waist, 0.5 * H, 90),
        *crown(c, 0, V, H, 90, 90, 1, 1),
        (c.waist, 0.5 * H, 270),
    )


def g_K(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    x = 0.70 * u
    f = 1.3 * F
    at = lambda y: 0.5 * V + (x - 0.5 * V) * (y - 0.36 * H) / (0.64 * H)
    return (
        stem(c, 0, 0, 0, H, V)
        + stem(c, 0.5 * V - 0.5 * f, x - f, 0.36 * H, H, f, foot=(0, 0), head=(1, 0.9), fall=0)
        + leg(
            c,
            (at(0.472 * H) - 0.45 * f, 0.472 * H),
            (at(0.600 * H) - 0.45 * f, 0.600 * H),
            0.80 * u,
            1.0 * V,
        )
    )


def g_L(c):
    H, V, u = c.H, c.V, c.u
    return stem(c, 0, 0, 0, H, V, foot=(1, 0)) + ledge(c, 0.5 * V, 0.58 * u, 0, 0.25 * H)


def g_M(c):
    W, H, V, F = 1.12 * c.u, c.H, c.V, c.F
    v, f = 1.10 * V, 1.12 * F
    y = 1.04 * H
    x0, x1, m, d = 0.125 * W, 0.845 * W - 0.5 * V, 0.485 * W, -0.03 * H
    left = stem(
        c, 0, x0, 0, y, f, foot=(0.95, 1), head=lambda r: [(r(0.965 * y), 0.965 * y), (x0, y)]
    )
    right = stem(
        c,
        W - V,
        x1,
        0,
        y,
        V,
        1.10 * V,
        foot=(0.9, 0.95),
        head=lambda r: peak(c, r, x1, y, deg(y, x1 + 0.1 * V - W + V)),
    )
    a, b = deg(y - d, x0 - m), deg(y - d, x1 + f - m)
    r = lambda z: x0 + v + (m - x0) * (y - z) / (y - d)
    l = lambda z: x1 - (x1 + f - m) * (y - z) / (y - d)
    n = cross((x0 + v, y), a, (x1, y), b)[1] - 0.35 * f
    return (
        left
        + shape((m, d), (r(n), n), *peak(c, r, x0, y, a))
        + shape((m, d), (l(0.95 * y) + f, 0.95 * y), (x1, y), (l(n), n))
        + right
    )


def g_N(c):
    W, H, V, F = 0.88 * c.u, c.H, c.V, c.F
    f, v = 1.2 * F, 1.30 * V
    y, d, x = 1.04 * H, -0.03 * H, -0.03 * H
    a = deg(y - d, x - W)
    r = lambda z: x + v + (W - x) * (y - z) / (y - d)
    left = stem(c, 0, 0, 0, 0.96 * H, f, foot=(1, 1), head=lambda r: [(f, 0.955 * H), (x, y)])
    z = y - (W - 0.5 * f - v - x) * (y - d) / (W - x)
    heavy = shape((W, d), (r(z), z), *peak(c, r, x, y, a))
    return (
        left
        + heavy
        + shape(
            (W, d),
            (W, 0.5 * H, 90),
            *crown(c, W - f, W, H, 90, 90, 1, 1, 0),
            (W - f, 0.5 * H, 270),
            (W - f, z - f, 270, None),
        )
    )


def g_O(c):
    return ring(c, 0, 1.04 * c.u, -c.o, c.H + c.o, 1.08 * c.V, c.F)


def g_P(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    return stem(c, 0, 0, 0, H, V, foot=(1, 1), head=(1, 0)) + bowl(
        c, 0.5 * V, 0.67 * u, 0.425 * H, H, 1.06 * V, F, F, 0.46
    )


def g_Q(c):
    H, u, t = c.H, c.u, c.tip
    W = 1.04 * u
    e = 1.42 * u if c.swash else 1.10 * u
    d = -0.17 * H if c.swash else -0.15 * H
    return g_O(c) + shape(
        (0.44 * W, 0.045 * H, None, -8),
        (0.80 * W, -0.115 * H, -28),
        (e, d, 10, None),
        (e - 0.3 * t, d + 0.9 * t, None, 188),
        (0.35 * W + 0.50 * e, 0.42 * d, 157),
        (0.56 * W, 0.035 * H, 172, None),
    )


def g_R(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    y = 0.465 * H + 0.5 * F
    return (
        stem(c, 0, 0, 0, H, V, foot=(1, 1), head=(1, 0))
        + bowl(c, 0.5 * V, 0.65 * u, 0.465 * H, H, 1.04 * V, F, F, 0.48)
        + leg(c, (0.25 * u, y), (0.44 * u, y), 0.79 * u, 1.16 * V)
    )


def g_S(c):
    W, H, V, F, o, t = 0.63 * c.u, c.H, 1.06 * c.V, 1.05 * c.F, c.o, c.tip
    upper = [
        (0.885 * W, 0.955 * H, None, 158),
        (0.50 * W, H + o, 180),
        (0.02 * W, 0.745 * H, 270),
        (0.38 * W, 0.475 * H, -31),
        (0.985 * W - V, 0.235 * H, 270),
        (0.47 * W, -o + F, 180),
    ]
    lower = [
        (0.985 * W, 0.275 * H, 90),
        (0.60 * W, 0.56 * H, 149),
        (0.02 * W + 0.92 * V, 0.775 * H, 90),
        (0.50 * W, H + o - F, 0),
        (0.87 * W, 0.715 * H, -62, None),
        (0.87 * W + t, 0.715 * H, None, 88),
    ]
    if c.swash:
        tail = [
            (-0.36 * W, 0.165 * H, 112, None),
            (-0.36 * W - 0.5 * t, 0.165 * H - 0.6 * t, None, -66),
            (0.36 * W, -0.060 * H, 0),
        ]
        upper[-1] = (0.40 * W, -0.060 * H + 1.3 * F, 180)
    else:
        tail = [
            (0.075 * W, 0.30 * H, 110, None),
            (0.075 * W - t, 0.30 * H, None, 268),
            (0.045 * W, 0.045 * H, 268, -18),
            (0.48 * W, -o, 0),
        ]
    return shape(*upper, *tail, *lower)


def g_T(c):
    W, H, V, F = 0.88 * c.u, c.H, c.V, c.F
    r = arm(c, 0.5 * W - 5, W, H, 0.21 * H)
    return (
        stem(c, (W - V) / 2, (W - V) / 2, 0, H - 0.5 * F, V, head=(0, 0))
        + r
        + [flip(k, 0.5 * W) for k in r]
    )


def g_U(c):
    W, H, V, F, o = 0.84 * c.u, c.H, c.V, c.F, c.o
    f = 1.2 * F
    y = 0.33 * H
    return shape(
        (0, y, 270),
        (0.50 * W, -o, 0),
        (W, y, 90),
        *crown(c, W - f, W, H, 90, 90, 1, 1, 0.01 * H),
        (W - f, y, 270),
        (0.54 * W, -o + 1.25 * F, 180),
        (V, 0.36 * H, 90),
        *crown(c, 0, V, H, 90, 90, 1, 0.9),
    )


def vee(c, x0, x, x1, v, f, left, right, d=None):
    "Heavy stroke down from x0 to the point at x, fine stroke up to x1; the serifs of both heads"
    H = c.H
    d = -0.03 * H if d is None else d
    a, b = deg(H - d, x0 - x), deg(H - d, x1 - x)
    n = cross((x0 + v, H), a, (x1 - f, H), b)
    return shape(
        (x, d), *crown(c, x1 - f, x1, H, b, b, *right, 0), n, *crown(c, x0, x0 + v, H, a, a, *left)
    )


def g_V(c):
    W, V, F = 0.96 * c.u, c.V, c.F
    return vee(c, 0, 0.515 * W, W, 1.12 * V, 1.14 * F, (1, 0.8), (0.9, 0.9))


def g_W(c):
    W, H, V, F = 1.44 * c.u, c.H, c.V, c.F
    v, f = 1.10 * V, 1.12 * F
    y, d, x = 1.04 * H, -0.03 * H, 0.46 * W
    m = 0.715 * W
    r = lambda z: x + v + (m - x) * (y - z) / (y - d)
    a, b = deg(y - d, x - m), deg(H - d, W - m)
    n = cross((x + v, y), a, (W - f, H), b)
    l = 0.285 * W
    g = deg(H - d, -l)
    e = deg(y - d, x + f - l)
    k = cross((v, H), g, (x, y), e)
    first = shape(
        (l, d),
        (x + f - 0.05 * y * (x + f - l) / (y - d), 0.95 * y),
        (x, y),
        k,
        *crown(c, 0, v, H, g, g, 1, 0.8),
    )
    return first + shape((m, d), *crown(c, W - f, W, H, b, b, 0.9, 0.9, 0), n, *peak(c, r, x, y, a))


def g_X(c):
    W, H, V, F = 0.90 * c.u, c.H, c.V, c.F
    v, f = 1.16 * V, 1.24 * F
    return stem(c, W - v, 0.04 * W, 0, H, v, foot=(0.7, 0.9), head=(1, 0.7)) + stem(
        c, 0.0 * W, 0.93 * W - f, 0, H, f, foot=(0.9, 0.9), head=(0.9, 0.9), fall=0
    )


def g_Y(c):
    W, H, V, F = 0.90 * c.u, c.H, c.V, c.F
    v, f = 1.20 * V, 1.24 * F
    x = 0.5 * W
    y = 0.40 * H
    l, r = x - 0.5 * V, x + 0.5 * V
    a, b = deg(H - y, -l), deg(H - y, W - r)
    n = cross((v, H), a, (W - f, H), b)
    return shape(
        *base(c, l, r, 0, 90, 90, 1, 1),
        (r, y),
        *crown(c, W - f, W, H, b, b, 0.9, 0.9, 0),
        n,
        *crown(c, 0, v, H, a, a, 1, 0.7),
        (l, y),
    )


def g_Z(c):
    W, H, V = 0.78 * c.u, c.H, c.V
    v = 1.13 * V
    return (
        [path((0, 0), (v, 0), (0.955 * W, H), (0.955 * W - v, H))]
        + [flip(k, 0.5 * W) for k in arm(c, 0.12 * W, W - 0.03 * W, H, 0.20 * H)]
        + ledge(c, 0.06 * W, 0.97 * W, 0, 0.23 * H)
    )


# ---------------------------------------------------------------- figures


def g_zero(c):
    return ring(c, 0, 0.66 * c.u, -c.o, c.H + c.o, 1.02 * c.V, c.F, 5)


def g_one(c):
    H, V, u, t = c.H, c.V, c.u, c.tip
    return stem(
        c,
        0,
        0,
        0,
        H,
        V,
        foot=(1.1, 1.1),
        head=lambda r: [
            (V, 1.02 * H, 90, None),
            (0.72 * V, 1.02 * H, None, 214),
            (-0.20 * u, 0.845 * H, 202, None),
            (-0.20 * u + 0.3 * t, 0.845 * H - t, None, 10),
            (0, 0.80 * H, 270),
        ],
    )


def g_two(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.58 * c.u
    return shape(
        (0, 0),
        (0.30 * W, 0),
        (0.27 * W, F, None, 40),
        (0.66 * W, 0.385 * H, 48),
        (0.95 * W, 0.72 * H, 90),
        (0.46 * W, H + o, 180),
        (0.06 * W, 0.92 * H, 204, None),
        (0.085 * W, 0.70 * H),
        (0.085 * W + t, 0.70 * H, None, 62),
        (0.43 * W, H + o - F, 0),
        (0.95 * W - V, 0.70 * H, 270),
        (0.42 * W, 0.345 * H, 226),
        (0, 0.05 * H, 220, None),
    ) + ledge(c, 0.1 * W, 0.97 * W, 0, 0.19 * H)


def g_three(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.57 * c.u
    m = 0.505 * H
    return shape(
        (0.07 * W, 0.92 * H, None, 26),
        (0.45 * W, H + o, 0),
        (0.88 * W, 0.765 * H, 270),
        (0.60 * W, m + 0.5 * F, 200, -14),
        (W, 0.275 * H, 270),
        (0.42 * W, -o, 180),
        (-0.03 * W, 0.075 * H, 146, None),
        (-0.03 * W + 0.5 * t, 0.075 * H + 0.8 * t, None, -30),
        (0.40 * W, -o + F, 0),
        (W - V, 0.265 * H, 90),
        (0.44 * W, m, 180),
        (0.30 * W, m),
        (0.31 * W, m + F),
        (0.43 * W, m + F, 0),
        (0.88 * W - 0.92 * V, 0.755 * H, 90),
        (0.42 * W, H + o - F, 180),
        (0.095 * W + t, 0.72 * H, 242, None),
        (0.095 * W, 0.72 * H),
    )


def g_four(c):
    H, V, F = c.H, c.V, c.F
    W = 0.66 * c.u
    x, y, f, b = 0.53 * W, 1.04 * H, 1.2 * F, 0.255 * H
    s = deg(y - b, x)
    return (
        stem(c, x, x, 0, y, V, foot=(0.85, 0.85), head=lambda r: peak(c, r, x, y, 90))
        + shape(
            (0, b),
            (f / math.sin(math.radians(s)) + 4, b + 0.5 * F),
            (x + 0.3 * V, y - 0.10 * H),
            (x, y),
        )
        + bar(0.0, W, b + 0.5 * F, F)
    )


def g_five(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.56 * c.u
    f = 1.1 * F
    x = 0.13 * W
    return (
        arm(c, x, 0.93 * W, H, 0.175 * H)
        + [
            path(
                (x - 0.02 * W, 0.50 * H),
                (x - 0.02 * W + f, 0.55 * H),
                (x + f, H - 0.5 * F),
                (x, H - 0.5 * F),
            )
        ]
        + shape(
            (x - 0.02 * W, 0.50 * H, None, 40),
            (0.47 * W, 0.635 * H, 0),
            (W, 0.315 * H, 270),
            (0.41 * W, -o, 180),
            (-0.03 * W, 0.075 * H, 146, None),
            (-0.03 * W + 0.5 * t, 0.075 * H + 0.8 * t, None, -30),
            (0.39 * W, -o + F, 0),
            (W - V, 0.305 * H, 90),
            (0.43 * W, 0.635 * H - 1.2 * F, 180),
            (x - 0.02 * W + f, 0.50 * H, 214, None),
        )
    )


def g_six(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.63 * c.u
    return [
        solid(
            path(
                (0.90 * W, 1.03 * H, 14, None),
                (0.90 * W - 0.4 * t, 1.03 * H + t, None, 192),
                (0, 0.32 * H, 270),
                (0.50 * W, -o, 0),
                (W, 0.295 * H, 90),
                (0.55 * W, 0.605 * H, 180),
                (0.90 * V, 0.505 * H, 214, 74),
            )
        ),
        ring(c, 0, W, -o, 0.605 * H, V, F)[1],
    ]


def g_seven(c):
    H, V, F = c.H, c.V, c.F
    W = 0.58 * c.u
    return [flip(k, 0.5 * W) for k in arm(c, 0.08 * W, W, H, 0.20 * H)] + shape(
        (0.20 * W, 0),
        (0.20 * W + 1.12 * V, 0, None, 74),
        (W, H, 52, None),
        (0.93 * W - 0.2 * V, H),
        (0.93 * W - 0.35 * V, H - F, None, 234),
        (0.20 * W, 0, 252, None),
    )


def g_eight(c):
    H, V, F, o = c.H, c.V, c.F, c.o
    W = 0.62 * c.u
    return ring(c, 0.08 * W, 0.92 * W, 0.50 * H, H + o, 0.92 * V, F, 20) + ring(
        c, 0, W, -o, 0.50 * H + 1.25 * F, V, F, 20
    )


def g_nine(c):
    return [turn(k, 0.315 * c.u, 0.5 * c.H) for k in g_six(c)]


# ---------------------------------------------------------------- points and signs


def drop(c, x, y, r):
    "A dot with a tail, for comma and apostrophe"
    return shape(
        (x + r, y, 90 + 45 + 12, 135 - 12),
        (x, y + 1.12 * r, 147, 213),
        (x - r, y, 237, 303),
        (x - 0.12 * r, y - 0.86 * r, 318, 240),
        (x - 0.95 * r, y - 2.15 * r, 222, None),
        (x - 0.80 * r, y - 2.35 * r, None, 36),
        (x + r, y, 82, None),
    )


def pt(c):
    return 0.60 * c.V


def g_period(c):
    return dot(c, 0, pt(c), pt(c))


def g_comma(c):
    return drop(c, 0, pt(c), pt(c))


def g_colon(c):
    return dot(c, 0, pt(c), pt(c)) + dot(c, 0, 0.565 * c.H, pt(c))


def g_semicolon(c):
    return drop(c, 0, pt(c), pt(c)) + dot(c, 0, 0.565 * c.H, pt(c))


def g_periodcentered(c):
    return dot(c, 0, 0.395 * c.H, 1.05 * pt(c))


def g_ellipsis(c):
    return [k for i in range(3) for k in dot(c, i * 0.30 * c.u, pt(c), 0.92 * pt(c))]


def g_exclam(c):
    H, V = c.H, c.V
    return shape(
        (-0.12 * V, 0.25 * H, None, None),
        (0.12 * V, 0.25 * H, None, 84),
        (0.56 * V, 0.90 * H, 84, 96),
        (-0.50 * V, 1.03 * H, 160, None),
        (-0.12 * V, 0.25 * H, 276, None),
    ) + g_period(c)


def g_question(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.50 * c.u
    x = 0.47 * W
    body = shape(
        (x - 0.11 * V, 0.25 * H),
        (x + 0.13 * V, 0.25 * H, None, 82),
        (0.68 * W, 0.47 * H, 44),
        (0.98 * W, 0.745 * H, 90),
        (0.46 * W, H + o, 180),
        (0.04 * W, 0.92 * H, 206, None),
        (0.07 * W, 0.715 * H),
        (0.07 * W + t, 0.715 * H, None, 62),
        (0.43 * W, H + o - F, 0),
        (0.98 * W - V, 0.735 * H, 270),
        (0.55 * W, 0.50 * H, 226),
        (x - 0.11 * V, 0.25 * H, 268, None),
    )
    return body + dot(c, x, pt(c), pt(c))


def tick(c, x):
    return shape(
        (x - 0.10 * c.V, 0.655 * c.H),
        (x + 0.10 * c.V, 0.655 * c.H),
        (x + 0.42 * c.V, 0.985 * c.H, 80, 110),
        (x - 0.40 * c.V, 1.02 * c.H, 160, None),
    )


def g_quotesingle(c):
    return tick(c, 0)


def g_quotedbl(c):
    return tick(c, 0) + tick(c, 1.15 * c.V)


def g_quoteright(c):
    return drop(c, 0, 0.93 * c.H, 0.92 * pt(c))


def g_quoteleft(c):
    return [turn(k, 0, 0.93 * c.H - 0.57 * pt(c)) for k in g_quoteright(c)]


def g_quotedblright(c):
    return g_quoteright(c) + [move(k, 1.45 * c.V) for k in g_quoteright(c)]


def g_quotedblleft(c):
    return g_quoteleft(c) + [move(k, 1.45 * c.V) for k in g_quoteleft(c)]


def dash(c, w):
    y, h, e = 0.365 * c.H, 1.45 * c.F, 0.5 * c.F
    return [path((0, y - h / 2), (w - e, y - h / 2), (w, y + h / 2), (e, y + h / 2))]


def g_hyphen(c):
    return dash(c, 0.32 * c.u)


def g_endash(c):
    return dash(c, 0.56 * c.u)


def g_emdash(c):
    return dash(c, 0.98 * c.u)


def g_slash(c):
    H, f = c.H, 1.35 * c.F
    w = 0.40 * c.u
    return [path((0, -0.10 * H), (f, -0.10 * H), (w + f, 1.06 * H), (w, 1.06 * H))]


def g_parenleft(c):
    H, V, t = c.H, c.V, 0.6 * c.tip
    w = 0.25 * c.u
    return shape(
        (w, 1.09 * H, None, 218),
        (0, 0.455 * H, 270),
        (w, -0.18 * H, 322, None),
        (w + t, -0.18 * H + t, None, 140),
        (0.66 * V, 0.455 * H, 90),
        (w + t, 1.09 * H - t, 40, None),
    )


def g_parenright(c):
    return [flip(k, 0.5 * 0.25 * c.u) for k in g_parenleft(c)]


def g_plus(c):
    w, y, h = 0.48 * c.u, 0.365 * c.H, 1.35 * c.F
    return bar(0, w, y, h) + bar(w / 2 - h / 2, w / 2 + h / 2, y, w)


def g_multiply(c):
    w, y, h = 0.36 * c.u, 0.365 * c.H, 1.45 * c.F
    r = cmath.exp(1j * math.pi / 4)
    z = complex(w / 2, y)
    return [
        [z + (s - z) * r for s in k]
        for k in bar(-0.12 * w, 1.12 * w, y, h) + bar(w / 2 - h / 2, w / 2 + h / 2, y, 1.24 * w)
    ]


def g_equal(c):
    return bar(0, 0.48 * c.u, 0.455 * c.H, 1.35 * c.F) + bar(0, 0.48 * c.u, 0.275 * c.H, 1.35 * c.F)


def g_greater(c):
    w, y, h, f = 0.40 * c.u, 0.365 * c.H, 0.215 * c.H, 1.45 * c.F
    return [
        path(
            (0, y - h),
            (w, y - 0.4 * f),
            (w, y + 0.4 * f),
            (0, y + h),
            (0, y + h - f),
            (w - 0.95 * f, y),
            (0, y - h + f),
        )
    ]


def g_less(c):
    return [flip(k, 0.20 * c.u) for k in g_greater(c)]


def g_percent(c):
    H, V, F, u = c.H, c.V, c.F, c.u
    a = ring(c, 0, 0.40 * u, 0.47 * H, H + c.o, 0.80 * V, 0.9 * F, 5)
    f = 1.2 * F
    return (
        a
        + [move(k, 0.62 * u, -0.47 * H - c.o) for k in a]
        + [
            path(
                (0.20 * u, -0.02 * H),
                (0.20 * u + f, -0.02 * H),
                (0.82 * u, 1.02 * H),
                (0.82 * u - f, 1.02 * H),
            )
        ]
    )


def g_ampersand(c):
    H, V, F, o, t = c.H, c.V, c.F, c.o, c.tip
    W = 0.88 * c.u
    f = 1.15 * F
    one = [
        (0.15 * W, 0.775 * H, 90),
        (0.38 * W, H + o, 0),
        (0.62 * W, 0.79 * H, 270),
        (0.41 * W, 0.485 * H, 214),
        (1.02 * V, 0.245 * H, 270),
        (0.40 * W, -o + 1.2 * F, 0),
        (0.835 * W - f, 0.44 * H, 78, None),
    ]
    two = [
        (0.835 * W, 0.44 * H, None, 258),
        (0.38 * W, -o, 180),
        (0, 0.235 * H, 90),
        (0.33 * W, 0.505 * H, 34),
        (0.62 * W - 0.66 * V, 0.785 * H, 90),
        (0.375 * W, H + o - F, 180),
        (0.15 * W + 0.86 * V, 0.79 * H, 270),
    ]
    heavy = [
        (0.15 * W, 0.775 * H, 270),
        (0.30 * W, 0.49 * H, -52),
        (0.80 * W, -0.005 * H, -26),
        (1.06 * W, 0.03 * H, 24, None),
        (1.06 * W - 0.4 * t, 0.03 * H + 0.7 * t, None, 204),
        (0.86 * W, 0.115 * H, 140),
        (0.44 * W, 0.565 * H, 126),
        (0.15 * W + 0.86 * V, 0.79 * H, 90),
    ]
    return [solid(path(*one, *two)), solid(path(*heavy))] + stem(
        replace(c, waist=0, k=0.42 * c.k),
        0.835 * W - f,
        0.845 * W - f,
        0.438 * H,
        0.495 * H,
        f,
        foot=(0, 0),
        head=(0.9, 0.8),
        fall=0,
    )


def g_numbersign(c):
    H, f, u = c.H, 1.2 * c.F, c.u
    s = 0.11 * H
    return (
        [
            path((x, 0.02 * H), (x + f, 0.02 * H), (x + f + s, 0.92 * H), (x + s, 0.92 * H))
            for x in (0.10 * u, 0.34 * u)
        ]
        + bar(0, 0.62 * u, 0.31 * H, f)
        + bar(0.04 * u, 0.66 * u, 0.62 * H, f)
    )


# ---------------------------------------------------------------- the characters

SIGNS = {
    ".": "period",
    ",": "comma",
    ":": "colon",
    ";": "semicolon",
    "·": "periodcentered",
    "…": "ellipsis",
    "!": "exclam",
    "?": "question",
    "'": "quotesingle",
    '"': "quotedbl",
    "’": "quoteright",
    "‘": "quoteleft",
    "”": "quotedblright",
    "“": "quotedblleft",
    "-": "hyphen",
    "–": "endash",
    "—": "emdash",
    "/": "slash",
    "(": "parenleft",
    ")": "parenright",
    "&": "ampersand",
}
COUNTS = {
    "0": "zero",
    "1": "one",
    "2": "two",
    "3": "three",
    "4": "four",
    "5": "five",
    "6": "six",
    "7": "seven",
    "8": "eight",
    "9": "nine",
    "+": "plus",
    "×": "multiply",
    "=": "equal",
    "<": "less",
    ">": "greater",
    "%": "percent",
    "#": "numbersign",
}
# The swung capitals: OpenType feature `swsh`, or these private characters for programs without it.
SWASH = {0xE04B: "K", 0xE051: "Q", 0xE052: "R", 0xE053: "S"}

CAPITALS = Cut()
SMALL = Cut(H=552, V=87, F=39, s=49, k=64, tip=9, o=10, w=1.06, waist=3)
FIGURES = Cut(H=620, V=92, F=40, s=50, k=66, tip=9, o=11, w=1.07, waist=3)
GAP = 182  # white between two upright strokes
SPACE = 205  # width of the word space
SCALE = 2  # 2000 units per em in the file
VERSION = "1.000"
DRAWN = 3881347200  # 29.12.2026 in seconds since 1904, so that every run writes the same bytes


def glyphs():
    "Name -> (code point, outline) of everything in the font but the space"
    draw = lambda name, cut: union(globals()["g_" + name](cut))
    r = {}
    for a in "ABCDEFGHIJKLMNOPQRSTUVWXYZ":
        r[a] = ord(a), draw(a, CAPITALS)
        r[a.lower()] = ord(a.lower()), draw(a, SMALL)
    for code, a in SWASH.items():
        r[a + ".swsh"] = code, draw(a, replace(CAPITALS, swash=True))
    for signs, cut in ((SIGNS, CAPITALS), (COUNTS, FIGURES)):
        for char, name in signs.items():
            r[name] = ord(char), draw(name, cut)
    return r


# ---------------------------------------------------------------- distances

ROWS = np.arange(-190, 760, 10.0)


def sides(outline):
    "Left and right edge of a glyph in every row of ROWS, nan where the row is empty"
    e = []
    for c in outline:
        for s in c:
            q = bez(s, np.linspace(0, 1, 2 if _straight(s) else 25))
            e.append(np.stack([q[:-1], q[1:]], 1))
    e = np.concatenate(e)
    a, b = e[:, 0], e[:, 1]
    left, right = np.full(len(ROWS), np.nan), np.full(len(ROWS), np.nan)
    for i, y in enumerate(ROWS + 0.5):
        m = (np.minimum(a.imag, b.imag) <= y) & (np.maximum(a.imag, b.imag) > y)
        if m.any():
            x = a.real[m] + (y - a.imag[m]) / (b.imag[m] - a.imag[m]) * (b.real[m] - a.real[m])
            left[i], right[i] = x.min(), x.max()
    return left, right


def slant(edge):
    "Slope of an edge in every row, 0 where the edge jumps"
    step = np.diff(edge) / (ROWS[1] - ROWS[0])
    below = np.concatenate([step[..., :1], step], -1)
    above = np.concatenate([step, step[..., -1:]], -1)
    return np.where(below * above > 0, np.where(abs(below) < abs(above), below, above), 0)


def fit(right, left, top, near=38.0, deep=130.0, reach=5):
    """Distance from one glyph's right edge to the next one's left edge at which the white between
    them looks like GAP: a mean of the gaps from the baseline to `top` in which the narrow ones
    count most, none deeper than GAP + `deep`; and nowhere, `reach` rows up or down, closer than `near`.
    Between two parallel slants (A V) the white is narrower than its rows, there the gap counts square
    to the edges. Works on whole tables of glyphs, the rows are the last axis"""
    right, left = np.broadcast_arrays(right, left)
    w = (ROWS >= 0) & (ROWS <= np.asarray(top)[..., None])
    open_right = np.where(np.isnan(right), np.nanmax(right, -1, keepdims=True) - 260, right)
    open_left = np.where(np.isnan(left), np.nanmin(left, -1, keepdims=True) + 260, left)
    a, b = slant(open_right), slant(open_left)
    square = 1 / np.hypot(1, np.where(a * b > 0, np.minimum(abs(a), abs(b)), 0))
    lo, hi = np.full(w.shape[:-1], -700.0), np.full(w.shape[:-1], 900.0)
    for _ in range(30):
        d = (lo + hi) / 2
        gaps = np.clip(d[..., None] + open_left - open_right, 1, GAP + deep) * square
        close = np.sqrt(w.sum(-1) / (w / gaps**2).sum(-1)) < GAP
        lo, hi = np.where(close, d, lo), np.where(close, hi, d)
    margin = [(0, 0)] * (right.ndim - 1) + [(reach, reach)]
    tall = np.pad(np.where(np.isnan(right), -np.inf, right), margin, constant_values=-np.inf)
    tall = np.lib.stride_tricks.sliding_window_view(tall, 2 * reach + 1, -1).max(-1)
    return np.maximum(d, near + (tall - np.where(np.isnan(left), np.inf, left)).max(-1))


# ---------------------------------------------------------------- the font file


def bearings(drawn):
    """Room to the left and right of every glyph, seen from x = 0 of its drawing, and the
    kerning of every pair, all from the same measure of white"""
    names = list(drawn)
    left, right = (np.array(e) for e in zip(*(sides(o) for _, o in drawn.values())))
    height = [
        SMALL.H if len(n) == 1 and n.islower() else CAPITALS.H if n[0].isupper() else FIGURES.H
        for n in names
    ]
    height = np.array(height)
    plain = np.where(
        (ROWS >= 0) & (ROWS <= CAPITALS.H), 0.0, np.nan
    )  # an upright edge without serifs
    least = 28  # white beside a letter
    before = np.maximum(fit(plain, left, height) - GAP / 2, least - np.nanmin(left, -1))
    after = np.maximum(fit(right, plain, height) - GAP / 2, least + np.nanmax(right, -1))
    pairs = fit(right[:, None], left[None], np.minimum(height[:, None], height[None]))
    kern = np.round((pairs - after[:, None] - before[None]) * SCALE).astype(int)
    kern = {
        (names[i], names[j]): int(kern[i, j]) for i, j in zip(*np.nonzero(abs(kern) >= 6 * SCALE))
    }
    return dict(zip(names, before)), dict(zip(names, after)), kern


def quadratic(outline, dx):
    "TrueType glyph of an outline moved by dx, its cubics as quadratics at most 0.3 units off"
    pen = TTGlyphPen(None)
    draw = Cu2QuPen(pen, 0.3 * SCALE, reverse_direction=True)
    for contour in outline:
        points = [[((z.real + dx) * SCALE, z.imag * SCALE) for z in s] for s in contour]
        draw.moveTo(points[0][0])
        for s, z in zip(contour, points):
            if _straight(s):
                draw.lineTo(z[3])
            else:
                draw.curveTo(*z[1:])
        draw.closePath()
    return pen.glyph()


def build(file):
    "Draws, spaces and kerns all glyphs and writes the font"
    drawn = glyphs()
    before, after, kern = bearings(drawn)
    box = [
        path((60, 0), (440, 0), (440, 700), (60, 700)),
        back(path((90, 30), (410, 30), (410, 670), (90, 670))),
    ]
    table = {".notdef": quadratic(box, 0), "space": quadratic([], 0)}
    width = {".notdef": 500, "space": SPACE}
    for name, (_, outline) in drawn.items():
        table[name] = quadratic(outline, before[name])
        width[name] = before[name] + after[name]

    fb = FontBuilder(1000 * SCALE, isTTF=True)
    fb.setupGlyphOrder(list(table))
    fb.setupCharacterMap(
        {32: "space", 160: "space", **{code: name for name, (code, _) in drawn.items()}}
    )
    fb.setupGlyf(table)
    fb.setupHorizontalMetrics(
        {
            name: (round(w * SCALE), table[name].xMin if table[name].numberOfContours else 0)
            for name, w in width.items()
        }
    )
    up, down = 820 * SCALE, 260 * SCALE
    fb.setupHorizontalHeader(ascent=up, descent=-down)
    fb.setupNameTable(
        dict(
            familyName="Openroad Caravan",
            styleName="Regular",
            fullName="Openroad Caravan",
            psName="OpenroadCaravan-Regular",
            uniqueFontIdentifier=f"Openroad Caravan {VERSION}",
            version=f"Version {VERSION}",
            copyright="Copyright 2026 The OpenRoad Authors",
            licenseDescription="GPL-3.0-or-later",
            licenseInfoURL="https://www.gnu.org/licenses/gpl-3.0.html",
        )
    )
    fb.setupOS2(
        version=4,
        sTypoAscender=up,
        sTypoDescender=-down,
        sTypoLineGap=0,
        usWinAscent=up,
        usWinDescent=down,
        sxHeight=SMALL.H * SCALE,
        sCapHeight=CAPITALS.H * SCALE,
        fsType=0,
        fsSelection=0x40 | 0x80,
    )
    fb.setupPost(underlinePosition=-120 * SCALE, underlineThickness=40 * SCALE)
    swashes = "".join(f"sub {a} by {a}.swsh;" for a in SWASH.values())
    pairs = "".join(f"pos {a} {b} {k};" for (a, b), k in kern.items())
    addOpenTypeFeaturesFromString(
        fb.font, f"feature swsh {{{swashes}}} swsh; feature kern {{{pairs}}} kern;"
    )
    old = KernTable_format_0()  # the same kerning once more, for programs that do not read GPOS
    old.version, old.coverage, old.apple, old.kernTable = 0, 1, False, kern
    fb.font["kern"] = newTable("kern")
    fb.font["kern"].version, fb.font["kern"].kernTables = 0, [old]
    fb.font["gasp"] = newTable("gasp")
    fb.font["gasp"].version = 1
    fb.font["gasp"].gaspRange = {0xFFFF: 0x000A}  # smooth at every size, never snapped to the grid
    fb.font["head"].created = fb.font["head"].modified = DRAWN
    fb.font.recalcTimestamp = False
    fb.save(file)
    return len(drawn), len(kern)


if __name__ == "__main__":
    target = (
        Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent)
        / "OpenroadCaravan-Regular.ttf"
    )
    print(target, "%d glyphs, %d kerning pairs" % build(target))
