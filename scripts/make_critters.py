#!/usr/bin/env python3
"""Makes the pictures of the small life in the world: assets/critters/*.png (graphics.ambient_life).

Each is a shape computed here and from nothing else: no photo and no picture of the
original goes in. They are pale, because the client tints them. Every run writes the
same bytes, so the files are not compressed.

Run: `python3 scripts/make_critters.py` (`--check` compares with the files instead)
"""

import math
import struct
import sys
import zlib
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent / "assets" / "critters"
SAMPLES = 4  # a side of the grid that smooths the edge of a texel


def smooth(low: float, high: float, x: float) -> float:
    x = min(max((x - low) / (high - low), 0.0), 1.0)
    return x * x * (3.0 - 2.0 * x)


def ellipse(x: float, y: float, middle: tuple, radii: tuple, turn: float) -> float:
    """How far out it is: 0 in the middle, 1 on the edge."""
    x, y = x - middle[0], y - middle[1]
    c, s = math.cos(turn), math.sin(turn)
    return math.hypot((c * x + s * y) / radii[0], (c * y - s * x) / radii[1])


def wing(x: float, y: float) -> tuple:
    """A right wing pair from above, its root at the left and its front at the top."""
    front = ellipse(x, y, (0.47, 0.34), (0.50, 0.25), -0.42)
    back = ellipse(x, y, (0.34, 0.70), (0.35, 0.25), 0.55)
    out = min(front, back)
    rim = smooth(0.72, 0.86, out)
    angle = math.atan2(y - 0.5, x)
    vein = 0.18 * smooth(0.9, 1.0, abs(math.cos(9.0 * angle))) * smooth(0.1, 0.4, x)
    dots = smooth(0.75, 0.95, math.cos(26.0 * angle)) * smooth(0.06, 0.02, abs(out - 0.9))
    light = (1.0 - vein) * (1.0 - 0.82 * rim) + 0.7 * dots
    return light, light, light, float(out < 1.0)


def glow(x: float, y: float) -> tuple:
    out = min(math.hypot(x - 0.5, y - 0.5) * 2.0, 1.0)
    return 1.0, 1.0, 1.0, 0.35 * (1.0 - out) ** 2 + 0.65 * smooth(0.28, 0.1, out)


def grain(x: int, y: int) -> float:
    """The same number for the same place."""
    n = (x * 374_761_393 + y * 668_265_263) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1_274_126_177) & 0xFFFFFFFF
    return ((n ^ (n >> 16)) & 0xFFFF) / 0xFFFF


def cloudy(x: float, y: float) -> float:
    i, j = math.floor(x), math.floor(y)
    u, v = smooth(0.0, 1.0, x - i), smooth(0.0, 1.0, y - j)
    top = grain(i, j) * (1.0 - u) + grain(i + 1, j) * u
    low = grain(i, j + 1) * (1.0 - u) + grain(i + 1, j + 1) * u
    return top * (1.0 - v) + low * v


def dust(x: float, y: float) -> tuple:
    """A veil with strands in it that run from left to right, the way the wind blows."""
    out = min(math.hypot(x - 0.5, y - 0.5) * 2.0, 1.0)
    veil = smooth(0.2, 0.8, cloudy(3.0 * x + 7.0, 2.0 * y + 3.0))
    strand = smooth(0.45, 0.85, cloudy(2.5 * x + 2.0 * y, 10.0 * y))
    return 1.0, 1.0, 1.0, smooth(1.0, 0.0, out) * (0.1 + 0.3 * veil + 0.6 * strand)


def leaf(x: float, y: float) -> tuple:
    """Its stem is at the left and its tip at the right."""
    along = min(max((x - 0.16) / 0.82, 0.0), 1.0)
    half = 0.36 * math.sin(math.pi * along**0.75) * (1.0 - 0.35 * along)
    off = abs(y - 0.5)
    rib = smooth(0.035, 0.01, off)
    vein = 0.15 * smooth(0.8, 1.0, math.cos(40.0 * (along - 0.9 * off)))
    light = 0.95 - 0.35 * rib - vein - 0.25 * smooth(0.5, 1.0, off / (half + 1e-6))
    return light, light, light, float(off < half or (x < 0.3 and off < 0.025))


PICTURES = {"wing": (48, wing), "glow": (32, glow), "dust": (48, dust), "leaf": (32, leaf)}


def texel(shape, size: int, column: int, row: int) -> bytes:
    """The color is the mean of all samples, so that no dark seam shows at the edge."""
    steps = [(i + 0.5) / SAMPLES for i in range(SAMPLES)]
    all_ = [shape((column + i) / size, (row + j) / size) for j in steps for i in steps]
    return bytes(round(255 * min(max(sum(c) / len(all_), 0.0), 1.0)) for c in zip(*all_))


def chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def render(size: int, shape) -> bytes:
    rows = (b"".join(texel(shape, size, x, y) for x in range(size)) for y in range(size))
    raw = b"".join(b"\0" + row for row in rows)
    # One stored block: what a zlib makes of it differs between its versions.
    stored = b"\x78\x01\x01" + struct.pack("<HH", len(raw), len(raw) ^ 0xFFFF) + raw
    stored += struct.pack(">I", zlib.adler32(raw))
    head = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    parts = [(b"IHDR", head), (b"IDAT", stored), (b"IEND", b"")]
    return b"\x89PNG\r\n\x1a\n" + b"".join(chunk(*part) for part in parts)


def main() -> int:
    check = "--check" in sys.argv[1:]
    stale = []
    FOLDER.mkdir(parents=True, exist_ok=True)
    for name, picture in PICTURES.items():
        path = FOLDER / f"{name}.png"
        data = render(*picture)
        if not check:
            path.write_bytes(data)
            print(f"{path.name}: {len(data)} bytes")
        elif not path.is_file() or path.read_bytes() != data:
            stale.append(path.name)
    if stale:
        print(f"not what the script makes: {', '.join(stale)}", file=sys.stderr)
    return bool(stale)


if __name__ == "__main__":
    sys.exit(main())
