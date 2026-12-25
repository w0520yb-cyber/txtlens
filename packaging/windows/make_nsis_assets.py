#!/usr/bin/env python3
"""Generate NSIS installer bitmap assets for TxtLens (needs Pillow).

Inputs (same directory as this script):
  nsis-assets/*.webp        AI-generated vertical welcome banner artwork
  txtlens-icon-1024.png     app icon (transparent corners)

Outputs (nsis-assets/):
  welcome.bmp   164x314  MUI_WELCOMEFINISHPAGE_BITMAP (also uninstaller)
  header.bmp    150x57   MUI_HEADERIMAGE_BITMAP (icon + "TxtLens" wordmark)

NSIS MUI2 bitmaps must be BMP; 24-bit is the safe common denominator.
Run:  python packaging/windows/make_nsis_assets.py
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
ASSETS = HERE / "nsis-assets"


def cover_crop(img: Image.Image, size: tuple[int, int]) -> Image.Image:
    """Resize + center-crop so the image covers `size` exactly."""
    tw, th = size
    scale = max(tw / img.width, th / img.height)
    resized = img.resize(
        (round(img.width * scale), round(img.height * scale)), Image.LANCZOS
    )
    x = (resized.width - tw) // 2
    # Bias the crop upward: the document/magnifier subject sits in the
    # upper half of the artwork, empty glow fills the bottom.
    y = max(0, (resized.height - th) // 4)
    return resized.crop((x, y, x + tw, y + th))


def find_font(size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for candidate in (
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "C:/Windows/Fonts/segoeuib.ttf",
        "C:/Windows/Fonts/msyhbd.ttc",
        "/System/Library/Fonts/Helvetica.ttc",
    ):
        if Path(candidate).exists():
            return ImageFont.truetype(candidate, size)
    return ImageFont.load_default()


def main() -> None:
    ASSETS.mkdir(exist_ok=True)

    banner_src = sorted(ASSETS.glob("*.webp"))
    if not banner_src:
        raise SystemExit("no banner .webp found in nsis-assets/")
    banner = Image.open(banner_src[0]).convert("RGB")
    welcome = cover_crop(banner, (164, 314))
    welcome.save(ASSETS / "welcome.bmp", "BMP")
    print(f"welcome.bmp 164x314 from {banner_src[0].name}")

    # Header: white background (MUI header area), icon left, wordmark right.
    header = Image.new("RGB", (150, 57), (255, 255, 255))
    icon = Image.open(HERE / "txtlens-icon-1024.png").convert("RGBA")
    icon = icon.resize((44, 44), Image.LANCZOS)
    header.paste(icon, (6, 6), icon)
    draw = ImageDraw.Draw(header)
    draw.text((56, 14), "TxtLens", font=find_font(22), fill=(29, 29, 31))
    header.save(ASSETS / "header.bmp", "BMP")
    print("header.bmp 150x57 (icon + TxtLens)")


if __name__ == "__main__":
    main()
