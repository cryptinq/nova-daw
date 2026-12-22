#!/usr/bin/env python3
"""Draws the icon of Nova and writes every size the installers need. Needs Pillow."""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

HERE = Path(__file__).parent / "icons"
S = 4096  # Drawn four times too large, then reduced.
BACK, EDGE, GOLD, PALE = (0x17, 0x18, 0x1B), (0x33, 0x36, 0x3C), (0xF2, 0xC1, 0x4E), (0xFF, 0xF1, 0xCF)


def u(x):
    return round(x * S / 1024)


def draw(margin):
    """A star made of the bars of a waveform, on a dark tile."""
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    box = (u(margin), u(margin), S - u(margin), S - u(margin))
    d.rounded_rectangle(box, u(200), BACK, EDGE, u(8))
    glow = Image.new("RGBA", (S, S), (*GOLD, 0))
    ImageDraw.Draw(glow).ellipse((u(332), u(332), u(692), u(692)), (*GOLD, 90))
    im.alpha_composite(glow.resize((512, 512)).filter(ImageFilter.GaussianBlur(35)).resize((S, S)))
    d = ImageDraw.Draw(im)
    width, step = 46, 74
    for i, half in enumerate([340, 168, 88, 44, 23]):
        color = PALE if i == 0 else tuple(round(g + (b - g) * i / 12) for g, b in zip(GOLD, BACK))
        for x in {512 - i * step, 512 + i * step}:
            d.rounded_rectangle((u(x - width / 2), u(512 - half), u(x + width / 2), u(512 + half)), u(width / 2), color)
    return im


def main():
    HERE.mkdir(exist_ok=True)
    full, mac = draw(32), draw(100)
    for n in (32, 64, 128, 256, 512):
        full.resize((n, n), Image.LANCZOS).save(HERE / f"{n}x{n}.png", optimize=True)
    full.resize((256, 256), Image.LANCZOS).save(HERE / "nova.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
    mac.resize((1024, 1024), Image.LANCZOS).save(HERE / "nova.icns")


main()
