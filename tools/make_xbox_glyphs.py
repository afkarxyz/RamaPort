"""Draw xbox_glyphs.bin, the Xbox button pictures shown in place of the PlayStation ones.

The game draws every button prompt from one 512x512 BC3 font texture. The pictures here are drawn from
scratch for the places of its buttons; nothing in the file comes from the game.

File, little endian: u16 count, then per picture u16 x, y, width, height (pixels in the font texture, all
multiples of 4) and its BC3 blocks, row by row. ps3recomp/libs/video/rsx_xbox_glyphs.c puts them in.
Usage: python tools/make_xbox_glyphs.py [preview.png]   (needs Pillow and NumPy)
"""
from pathlib import Path
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
FONT = ROOT / "launcher/src/bin/ramaport/astryx/assets/themes/fonts/poppins/Poppins-Bold.ttf"
OUT = ROOT / "ps3recomp/libs/video/xbox_glyphs.bin"
SCALE = 8                                     # how much larger the pictures are drawn
WHITE, BLACK = (255, 255, 255, 255), (12, 12, 16, 255)
RIM, RIM_LOW = (168, 170, 182), (96, 98, 110)
MID, DARK = (78, 80, 92), (28, 29, 36)


class Picture:
    """A cell of the font texture; coordinates are pixels from its top left corner."""

    def __init__(self, x, y, w, h):
        self.rect, self.image = (x, y, w, h), Image.new("RGBA", (w * SCALE, h * SCALE), (0, 0, 0, 0))

    def shape(self, draw, top, bottom=None):
        """What draw(d) covers, filled with a vertical gradient."""
        mask = Image.new("L", self.image.size, 0)
        draw(ImageDraw.Draw(mask))
        y0, y1 = mask.getbbox()[1::2]
        t = ((np.arange(self.image.height) - y0) / (y1 - y0)).clip(0, 1)[:, None, None]
        rgb = np.array(top) * (1 - t) + np.array(bottom or top) * t
        rgb = np.broadcast_to(rgb, (*mask.size[::-1], 3)).astype(np.uint8)
        self.image.alpha_composite(Image.merge("RGBA", (*Image.fromarray(rgb, "RGB").split(), mask)))

    def circle(self, cx, cy, r, top, bottom=None):
        self.shape(lambda d: d.ellipse([v * SCALE for v in (cx - r, cy - r, cx + r, cy + r)], 255), top, bottom)

    def text(self, value, cx, cy, size, stroke=1.6):
        font = ImageFont.truetype(str(FONT), int(size * SCALE))
        d = ImageDraw.Draw(self.image)
        # Centre the letters themselves: the font's own line box sits lower.
        x0, y0, x1, y1 = d.textbbox((0, 0), value, font=font)
        d.text((cx * SCALE - (x0 + x1) / 2, cy * SCALE - (y0 + y1) / 2), value, font=font, fill=WHITE,
               stroke_width=int(stroke * SCALE), stroke_fill=BLACK)


def face(x, letter, top, bottom):
    p = Picture(x, 232, 48, 48)
    p.circle(24.5, 24, 23, BLACK[:3])
    p.circle(24.5, 24, 21.4, [min(255, v + 70) for v in top], bottom)
    p.circle(24.5, 24, 19.2, top, bottom)
    p.text(letter, 24.5, 24, 34)
    return p


def trigger(x, label):
    # Tall, with the lower outer corner in a wide curve.
    p = Picture(x, 288, 56, 48)
    left = label[0] == "L"

    def body(inset):
        def draw(d):
            x0, y0, x1, y1 = (v * SCALE for v in (3 + inset, inset, 55 - inset, 48 - inset))
            small, wide = (7 - inset) * SCALE, (24 - inset) * SCALE
            d.rounded_rectangle([x0, y0, x1, y1], small, 255)
            corner = x0 if left else x1 - wide
            d.rectangle([corner, y1 - wide, corner + wide, y1 + 1], 0)
            ex = x0 if left else x1 - 2 * wide
            d.pieslice([ex, y1 - 2 * wide, ex + 2 * wide, y1], 90 if left else 0, 180 if left else 90, 255)
        return draw
    p.shape(body(0), BLACK[:3])
    p.shape(body(1.4), RIM, RIM_LOW)
    p.shape(body(3.4), MID, DARK)
    p.text(label, 29.5 if left else 28.5, 21, 30)
    return p


def bumper(x, y, label):
    p = Picture(x, y, 56, 28)
    top = 2 if y == 296 else 3

    def body(inset):
        return lambda d: d.rounded_rectangle([v * SCALE for v in (3 + inset, top + inset, 55 - inset, top + 25 - inset)],
                                             (9 - inset) * SCALE, 255)
    p.shape(body(0), BLACK[:3])
    p.shape(body(1.2), RIM, RIM_LOW)
    p.shape(body(2.8), MID, DARK)
    p.text(label, 29, top + 12.5, 24, 1.4)
    return p


def stick(x, letter):
    p = Picture(x, 288, 40, 48)
    p.circle(20, 24, 20, BLACK[:3])
    p.circle(20, 24, 18.6, RIM, RIM_LOW)
    p.circle(20, 24, 16.4, DARK, MID)
    p.circle(20, 24, 13.6, MID, DARK)
    p.text(letter, 20, 24, 27)
    return p


def system(x, w, kind):
    p = Picture(x, 288, w, 48)
    c = w / 2
    p.circle(c, 24, 20, BLACK[:3])
    p.circle(c, 24, 18.6, RIM, RIM_LOW)
    p.circle(c, 24, 16.4, MID, DARK)
    d = ImageDraw.Draw(p.image)

    def rect(x0, y0, x1, y1, **style):
        d.rounded_rectangle([v * SCALE for v in (c + x0, 24 + y0, c + x1, 24 + y1)], 1.5 * SCALE, **style)
    if kind == "menu":
        for y in (-7, 0, 7):
            rect(-9.5, y - 1.8, 9.5, y + 1.8, fill=WHITE)
    else:  # view: two overlapping windows
        rect(-10, -8.5, 4, 3, outline=WHITE, width=int(2.6 * SCALE))
        rect(-5.5, -4.5, 11, 9.5, fill=(50, 51, 60, 255))
        rect(-4, -3, 10, 8.5, outline=WHITE, width=int(2.6 * SCALE))
    return p


def dpad():
    p = Picture(28, 288, 48, 48)

    def cross(inset):
        def draw(d):
            for box in ((16.5, 1, 31.5, 47), (1, 16.5, 47, 31.5)):
                d.rounded_rectangle([v * SCALE for v in (box[0] + inset, box[1] + inset, box[2] - inset, box[3] - inset)],
                                    (4.5 - inset) * SCALE, 255)
        return draw
    p.shape(cross(0), BLACK[:3])
    p.shape(cross(1.4), RIM, RIM_LOW)
    p.shape(cross(3.2), MID, DARK)
    d = ImageDraw.Draw(p.image)
    for dx, dy in ((0, -1), (0, 1), (-1, 0), (1, 0)):
        tip, base = 18, 12.5
        points = [(24 + dx * tip, 24 + dy * tip)] + [(24 + dx * base + s * dy * 3.8, 24 + dy * base + s * dx * 3.8) for s in (1, -1)]
        d.polygon([(a * SCALE, b * SCALE) for a, b in points], WHITE)
    return p


def pictures():
    return [
        face(228, "Y", (236, 176, 20), (170, 112, 0)),    # triangle
        face(312, "A", (96, 184, 40), (38, 112, 14)),     # cross
        face(368, "X", (40, 128, 232), (8, 70, 158)),     # square
        face(452, "B", (226, 52, 44), (146, 14, 14)),     # circle
        dpad(),
        stick(88, "L"),
        stick(144, "R"),
        system(200, 44, "menu"),                          # START
        system(248, 56, "view"),                          # SELECT
        trigger(304, "LT"),                               # L2
        bumper(360, 296, "LB"),                           # L1
        trigger(416, "RT"),                               # R2
        bumper(4, 352, "RB"),                             # R1
    ]


def shrink(image):
    """Average premultiplied colour, then spread edge colours outward so no dark fringe is encoded."""
    h, w = image.height // SCALE, image.width // SCALE
    a = np.asarray(image, np.float64).reshape(h, SCALE, w, SCALE, 4)
    alpha = a[..., 3:].mean((1, 3))
    rgb = (a[..., :3] * a[..., 3:]).sum((1, 3)) / np.maximum(a[..., 3:].sum((1, 3)), 1e-9)
    known = alpha[..., 0] > 0
    for _ in range(4):
        total, count = np.zeros_like(rgb), np.zeros(known.shape)
        for shift in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            near = np.roll(known, shift, (0, 1))
            total += np.roll(rgb, shift, (0, 1)) * near[..., None]
            count += near
        grow = ~known & (count > 0)
        rgb[grow] = total[grow] / count[grow][:, None]
        known |= grow
    return np.concatenate((rgb, alpha), 2).round().clip(0, 255)


def pack565(c):
    r, g, b = (c * (31, 63, 31) / 255).round().astype(int)
    return int(r << 11 | g << 5 | b)


def unpack565(v):
    return np.array([(v >> 11) * 255 / 31, (v >> 5 & 63) * 255 / 63, (v & 31) * 255 / 31])


def bc3(block):
    """One 4x4 RGBA block: endpoints along the main colour axis, then the nearest entries."""
    rgb, alpha = block[:, :3], block[:, 3]
    hi, lo = int(alpha.max()), int(alpha.min())
    if hi == lo:
        out = struct.pack("BB6x", hi, lo)
    else:
        table = np.array([hi, lo] + [((7 - i) * hi + i * lo) / 7 for i in range(1, 7)])
        bits = sum(int(k) << 3 * i for i, k in enumerate(np.abs(alpha[:, None] - table).argmin(1)))
        out = struct.pack("BB", hi, lo) + bits.to_bytes(6, "little")
    seen = rgb[alpha > 0] if (alpha > 0).any() else rgb
    mean = seen.mean(0)
    axis = np.linalg.eigh((seen - mean).T @ (seen - mean))[1][:, -1]
    along = (seen - mean) @ axis
    best = None
    for inset in (0, 1 / 16, 1 / 8):
        span = along.max() - along.min()
        ends = [pack565((mean + axis * t).clip(0, 255)) for t in (along.max() - span * inset, along.min() + span * inset)]
        c0, c1 = max(ends), min(ends)
        p, q = unpack565(c0), unpack565(c1)
        distance = ((rgb[:, None] - np.array([p, q, (2 * p + q) / 3, (p + 2 * q) / 3])) ** 2).sum(2)
        picks = distance.argmin(1) if c0 != c1 else np.zeros(16, int)
        error = (distance[np.arange(16), picks] * (alpha > 0)).sum()
        if best is None or error < best[0]:
            best = error, struct.pack("<HHI", c0, c1, sum(int(k) << 2 * i for i, k in enumerate(picks)))
    return out + best[1]


if __name__ == "__main__":
    drawn = [(p.rect, shrink(p.image)) for p in pictures()]
    data = struct.pack("<H", len(drawn))
    for (x, y, w, h), px in drawn:
        data += struct.pack("<4H", x, y, w, h)
        data += b"".join(bc3(px[by:by + 4, bx:bx + 4].reshape(16, 4)) for by in range(0, h, 4) for bx in range(0, w, 4))
    OUT.write_bytes(data)
    if len(sys.argv) > 1:
        sheet = Image.new("RGBA", (512, 160), (90, 60, 120, 255))
        for (x, y, w, h), px in drawn:
            sheet.alpha_composite(Image.fromarray(px.astype(np.uint8), "RGBA"), (x, y - 228))
        sheet.save(sys.argv[1])
