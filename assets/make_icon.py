"""Draws the app icon: assets/litebrisk-dock.png and assets/litebrisk-dock.ico. Needs Pillow:
`python assets/make_icon.py`.

A rounded square with a dock at its bottom: four tiles, the second grown as under the
pointer. Small sizes are drawn on their own, with three tiles, so they stay readable."""
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = Path(__file__).parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
OVERSAMPLE = 8
TOP, BOTTOM = (38, 62, 120), (92, 150, 236)


def rounded(size, box, radius):
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius=radius, fill=255)
    return mask


def draw(size):
    small = size <= 32
    n = size * OVERSAMPLE
    at = lambda *part: tuple(round(p * n) for p in part)
    icon = Image.new("RGBA", (n, n), (0, 0, 0, 0))

    ramp = Image.linear_gradient("L").resize((n, n))
    channels = [ramp.point(lambda v, a=a, b=b: round(a + (b - a) * v / 255)) for a, b in zip(TOP, BOTTOM)]
    body = Image.merge("RGB", channels).convert("RGBA")
    edge = 0.03
    icon.paste(body, (0, 0), rounded(n, at(edge, edge, 1 - edge, 1 - edge), round(0.21 * n)))

    # The dock's own strip.
    strip = rounded(n, at(0.10, 0.56, 0.90, 0.86), round(0.10 * n))
    icon.alpha_composite(Image.composite(Image.new("RGBA", (n, n), (255, 255, 255, 70)), Image.new("RGBA", (n, n)), strip))

    if small:
        tiles = [(0.17, 0.18), (0.38, 0.27), (0.68, 0.16)]
    else:
        tiles = [(0.155, 0.145), (0.325, 0.235), (0.585, 0.135), (0.735, 0.11)]
    base = 0.80
    for left, edge_length in tiles:
        box = at(left, base - edge_length, left + edge_length, base)
        tile = rounded(n, box, round(edge_length * 0.26 * n))
        if not small:
            shadow = tile.filter(ImageFilter.GaussianBlur(0.012 * n)).point(lambda v: v // 4)
            shadow = ImageChops.offset(shadow, 0, round(0.010 * n))
            icon.paste((10, 20, 50, 255), (0, 0), ImageChops.multiply(shadow, icon.getchannel("A")))
        icon.paste((255, 255, 255, 255), (0, 0), tile)
    return icon.resize((size, size), Image.LANCZOS)


def main():
    images = [draw(size) for size in SIZES]
    images[-1].save(HERE / "litebrisk-dock.png", optimize=True)
    images[-1].save(
        HERE / "litebrisk-dock.ico",
        sizes=[(s, s) for s in SIZES],
        append_images=images[:-1],
    )


if __name__ == "__main__":
    main()
