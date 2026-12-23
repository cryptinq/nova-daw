#!/usr/bin/env python3
"""Draws the icon of Nova, writes every size the installers need and the logo of the splash.
Needs NumPy and Pillow."""
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

HERE = Path(__file__).parent / "icons"
LOGO = Path(__file__).parent.parent / "crates/nova-ui/assets/logo.rgba"
S = 2048  # Pixels of the drawing, which is 1024 units wide.
K = S / 1024
Y, X = np.mgrid[0:S, 0:S] / K
LIGHT = [(0, (0x5B, 0x6C, 0xFF)), (0.45, (0xA8, 0x7B, 0xFF)), (0.75, (0xFF, 0x7E, 0xB6)), (1, (0xFF, 0xB8, 0x6B))]
NIGHT = [(0, (0x1C, 0x1D, 0x2B)), (1, (0x0A, 0x0B, 0x10))]
STAR, WARM = np.array([255, 250, 245.0]), np.array([255, 226, 214.0])


def gradient(stops, t):
    at = [a for a, _ in stops]
    return np.stack([np.interp(t, at, [c[i] for _, c in stops]) for i in range(3)], -1)


def inside(distance):
    return np.clip(0.5 - distance * K, 0, 1)


def disc(x, y, r):
    return inside(np.hypot(X - x, Y - y) - r)


def blur(a, radius):
    im = Image.fromarray((np.clip(a, 0, 1) * 255).astype("uint8"))
    return np.asarray(im.filter(ImageFilter.GaussianBlur(radius * K))) / 255


def light():
    """The crescent, the star, and their glows: (colour, opacity) from back to front."""
    crescent = np.clip(disc(496, 528, 282) - disc(454, 570, 234), 0, 1)
    x, y, r, p = 690, 334, 206, 0.44
    star = np.clip((1 - ((abs(X - x) / r) ** p + (abs(Y - y) / r) ** p)) * r * K * 0.35 + 0.5, 0, 1)
    colour = gradient(LIGHT, (X - Y + 524) / 1050)
    return [(colour, blur(crescent, 70) * 0.6), (colour, crescent), (WARM, blur(star, 34) * 0.8), (STAR, star)]


def tile():
    r, half = 226, 480
    dx, dy = (np.maximum(abs(v - 512) - (half - r), 0) for v in (X, Y))
    d = np.hypot(dx, dy) - r
    edge = np.clip(1 - abs(d + 3) / 3, 0, 1)[..., None] * 0.1
    return gradient(NIGHT, (Y + 0.3 * X) / 1330) * (1 - edge) + 255 * edge, inside(d)


def image(colour, alpha):
    return Image.fromarray(np.dstack([np.clip(colour, 0, 255), alpha * 255]).astype("uint8"), "RGBA")


def main():
    HERE.mkdir(exist_ok=True)
    layers = light()
    colour, alpha = tile()
    for c, a in layers:
        colour = colour * (1 - a[..., None]) + c * a[..., None]
    full = image(colour, alpha)
    for n in (32, 64, 128, 256, 512):
        full.resize((n, n), Image.LANCZOS).save(HERE / f"{n}x{n}.png", optimize=True)
    full.resize((256, 256), Image.LANCZOS).save(HERE / "nova.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
    # macOS wants more room around the tile.
    mac, inner = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0)), full.resize((880, 880), Image.LANCZOS)
    mac.paste(inner, (72, 72))
    mac.save(HERE / "nova.icns")

    # Without its tile, opacity already multiplied, as the splash draws it.
    colour, alpha = np.zeros((S, S, 3)), np.zeros((S, S))
    for c, a in layers:
        colour, alpha = colour * (1 - a[..., None]) + c * a[..., None], alpha + a * (1 - alpha)
    side = 336
    planes = [colour[..., i] for i in range(3)] + [alpha * 255]
    small = [np.asarray(Image.fromarray(p.astype("float32")).resize((side, side), Image.BOX)) for p in planes]
    LOGO.write_bytes(np.clip(np.dstack(small), 0, 255).round().astype("uint8").tobytes())


main()
