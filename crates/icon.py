"""Draws ocd.ico, the same sign as crates/window/src/badge.rs."""
import math, pathlib
from PIL import Image, ImageDraw

SCALE = 16


def draw(size):
    s = size * SCALE
    angle = math.radians(160)
    dx, dy = math.sin(angle), -math.cos(angle)
    length = abs(s * dx) + abs(s * dy)
    top, bottom = (0x2E, 0xA8, 0xFF), (0x0A, 0x5F, 0xC4)
    small = Image.new("RGB", (64, 64))
    for y in range(64):
        for x in range(64):
            at = (((x + .5) / 64 - .5) * s * dx + ((y + .5) / 64 - .5) * s * dy) / length + .5
            small.putpixel((x, y), tuple(round(a + (b - a) * min(max(at, 0), 1)) for a, b in zip(top, bottom)))
    mask = Image.new("L", (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, s - 1, s - 1), s * .2, fill=255)
    out = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    out.paste(small.resize((s, s), Image.BICUBIC), (0, 0), mask)
    pen = ImageDraw.Draw(out)
    part, gap = s * .24, s * .08
    start = (s - 2 * part - gap) / 2
    for row in range(2):
        for column in range(2):
            x, y = start + column * (part + gap), start + row * (part + gap)
            box = (x, y, x + part, y + part)
            if (row, column) == (1, 1):
                pen.rounded_rectangle(box, s * .04, outline="white", width=round(max(size / 32, 1) * SCALE))
            else:
                pen.rounded_rectangle(box, s * .04, fill="white")
    return out.resize((size, size), Image.LANCZOS)


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pictures = [draw(size) for size in sizes]
pictures[-1].save(pathlib.Path(__file__).with_name("ocd.ico"), sizes=[(s, s) for s in sizes], append_images=pictures[:-1])
