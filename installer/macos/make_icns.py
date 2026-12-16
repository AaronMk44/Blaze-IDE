"""Writes assets/blaze.icns, the icon of the macOS app (Blaze.app).

The drawing is the one in crates/blaze/src/logo.rs: keep the numbers below the same as
there. Run it again when the logo changes: python installer/macos/make_icns.py
Needs numpy and Pillow.
"""

import io
import struct
from pathlib import Path

import numpy as np
from PIL import Image

BOLT = (0xE8, 0x95, 0x5F)
BOLT_DEEP = (0xC8, 0x74, 0x3F)
BACKGROUND = (0x1E, 0x1F, 0x23)
CORNER = 0.17
UPPER = [(0.605, 0.080), (0.250, 0.531), (0.506, 0.531)]
LOWER = [(0.506, 0.463), (0.767, 0.463), (0.392, 0.923)]

# Samples per pixel, each way.
SS = 4

# icns entry type -> pixel size. All of these hold PNG data.
ENTRIES = [
    (b"ic11", 32),  # 16pt @2x
    (b"ic12", 64),  # 32pt @2x
    (b"ic07", 128),
    (b"ic13", 256),  # 128pt @2x
    (b"ic08", 256),
    (b"ic14", 512),  # 256pt @2x
    (b"ic09", 512),
    (b"ic10", 1024),  # 512pt @2x
]


def in_triangle(x, y, tri):
    (a, b, c) = tri

    def side(p, q):
        return (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])

    d1, d2, d3 = side(a, b), side(b, c), side(c, a)
    has_neg = (d1 < 0) | (d2 < 0) | (d3 < 0)
    has_pos = (d1 > 0) | (d2 > 0) | (d3 > 0)
    return ~(has_neg & has_pos)


def icon(size):
    """The icon as a size x size RGBA image."""
    n = size * SS
    at = (np.arange(n, dtype=np.float64) + 0.5) / n
    x, y = np.meshgrid(at, at)
    cx = np.clip(x, CORNER, 1 - CORNER)
    cy = np.clip(y, CORNER, 1 - CORNER)
    inside = (x - cx) ** 2 + (y - cy) ** 2 <= CORNER * CORNER
    lower = in_triangle(x, y, LOWER)
    upper = in_triangle(x, y, UPPER) & ~lower

    rgb = np.empty((n, n, 3), dtype=np.float64)
    rgb[:] = BACKGROUND
    rgb[upper] = BOLT
    rgb[lower] = BOLT_DEEP
    rgb[~inside] = 0

    # Colour: the average over the covered samples. Alpha: the share that is covered.
    blocks = lambda a: a.reshape(size, SS, size, SS, -1).sum(axis=(1, 3))
    covered = blocks(inside.astype(np.float64))
    color = blocks(rgb) / np.maximum(covered, 1)
    alpha = covered * 255 / (SS * SS)
    rgba = np.concatenate([color, alpha], axis=2).astype(np.uint8)
    return Image.fromarray(rgba, "RGBA")


def png(image):
    out = io.BytesIO()
    image.save(out, format="PNG", optimize=True)
    return out.getvalue()


def main():
    pngs = {}
    body = b""
    for kind, size in ENTRIES:
        if size not in pngs:
            pngs[size] = png(icon(size))
        data = pngs[size]
        body += kind + struct.pack(">I", len(data) + 8) + data
    path = Path(__file__).resolve().parents[2] / "assets" / "blaze.icns"
    path.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)
    print(f"wrote {path} ({path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
