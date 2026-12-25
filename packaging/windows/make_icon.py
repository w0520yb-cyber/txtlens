#!/usr/bin/env python3
"""Regenerate txtlens.ico + transparent txtlens-icon-1024.png from the master.

The master artwork (blue-violet gradient rounded square, white notepad,
cyan speed streaks) was AI-generated on an opaque white background, so the
rounded corners showed white wedges on the desktop. This script removes
that background by flood-filling from the four corners through near-white
pixels only, so the white notepad inside the artwork is untouched.

Edge pixels are anti-aliased without a white halo: alpha is estimated from
how white the pixel is (min RGB channel), and the colour is un-blended
from white, so semi-transparent edge pixels carry the artwork colour.

Flood fill is restricted to the four corner zones (outer 32% on both axes)
and to pixels outside the rounded-corner arc (radius ~20% of size), as a
safety net against leaking through the cyan glow into the white notepad.

Requires Pillow: pip install Pillow
Idempotent: re-running on the already-transparent PNG keeps it unchanged.
"""
from collections import deque
from pathlib import Path

from PIL import Image, ImageChops

HERE = Path(__file__).resolve().parent
MASTER = HERE / "txtlens-icon-1024.png"
OUT_ICO = HERE / "txtlens.ico"
SIZES = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]

# A pixel is flood-passable when its darkest channel is above this: the
# artwork's saturated blue/violet/cyan all have a near-zero channel, while
# the white background and its anti-aliased edge do not.
PASS_MIN = 60
CORNER_ZONE = 0.32  # fraction of width/height, from each corner


def remove_white_corners(img: Image.Image) -> Image.Image:
    img = img.convert("RGBA")
    w, h = img.size
    r, g, b, a = img.split()
    min_channel = ImageChops.darker(ImageChops.darker(r, g), b)
    min_px = min_channel.load()
    alpha_px = a.load()
    zone_x, zone_y = int(w * CORNER_ZONE), int(h * CORNER_ZONE)

    # Rounded-corner arc: centre inset by the radius from each corner.
    # Only pixels outside 85% of the radius may be flood-filled; the white
    # background lives there, the notepad (well inside the arc) cannot leak.
    radius = 0.20 * min(w, h)
    arc_limit_sq = (0.85 * radius) ** 2

    def in_corner_zone(x: int, y: int) -> bool:
        if not ((x < zone_x or x >= w - zone_x) and (y < zone_y or y >= h - zone_y)):
            return False
        cx = radius if x < w / 2 else w - radius
        cy = radius if y < h / 2 else h - radius
        return (x - cx) ** 2 + (y - cy) ** 2 > arc_limit_sq

    def passable(x: int, y: int) -> bool:
        return in_corner_zone(x, y) and (
            alpha_px[x, y] < 255 or min_px[x, y] > PASS_MIN
        )

    visited = bytearray(w * h)
    queue = deque()
    for cx, cy in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]:
        if passable(cx, cy) and not visited[cy * w + cx]:
            visited[cy * w + cx] = 1
            queue.append((cx, cy))
    region = []
    while queue:
        x, y = queue.popleft()
        region.append((x, y))
        for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
            if (
                0 <= nx < w
                and 0 <= ny < h
                and not visited[ny * w + nx]
                and passable(nx, ny)
            ):
                visited[ny * w + nx] = 1
                queue.append((nx, ny))

    px = img.load()
    for x, y in region:
        red, green, blue, alpha = px[x, y]
        if alpha == 0:
            continue
        # Alpha from whiteness: pure white -> 0, min channel at PASS_MIN -> 255.
        frac = (255 - min(red, green, blue)) / (255 - PASS_MIN)
        frac = max(0.0, min(1.0, frac))
        if frac < 0.04:  # near-white background noise -> fully transparent
            frac = 0.0
        new_alpha = round(255 * frac)
        if new_alpha == 0:
            px[x, y] = (0, 0, 0, 0)
        elif new_alpha < 255:
            # Un-blend from white so no white halo remains on dark desktops.
            def unblend(c: int) -> int:
                return max(0, min(255, round((c - (1 - frac) * 255) / frac)))

            px[x, y] = (unblend(red), unblend(green), unblend(blue), new_alpha)
    return img


def main() -> None:
    master = remove_white_corners(Image.open(MASTER))
    # Keep a true 1024x1024 transparent master.
    master = master.resize((1024, 1024), Image.LANCZOS)
    master.save(MASTER)
    master.save(OUT_ICO, format="ICO", sizes=SIZES)
    corners = [
        master.getpixel(p)[3]
        for p in [(0, 0), (1023, 0), (0, 1023), (1023, 1023)]
    ]
    print(f"wrote {MASTER} and {OUT_ICO} sizes={SIZES}")
    print(f"corner alphas={corners} center alpha={master.getpixel((512, 512))[3]}")


if __name__ == "__main__":
    main()
