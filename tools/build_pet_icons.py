"""Draws the bunny shelter icon (doc/assets/items.md). Run from the repo root."""

from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 128
SCALE = 4
OUT = Path("client/public/items/objects")
DARK = "#231c1a"


def ellipse(draw, cx, cy, rx, ry, fill):
    box = [(cx - rx) * SCALE, (cy - ry) * SCALE, (cx + rx) * SCALE, (cy + ry) * SCALE]
    draw.ellipse(box, fill=fill, outline=DARK, width=SCALE * 2)


def draw_bunny():
    """Seated pet in a raised three-quarter view, turned toward the viewer's left."""
    image = Image.new("RGBA", (SIZE * SCALE, SIZE * SCALE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    fur, accent, inner = "#efe9df", "#ffffff", "#eeb3bb"
    ellipse(draw, 104, 96, 10, 10, accent)
    ellipse(draw, 76, 88, 34, 28, fur)
    ellipse(draw, 62, 96, 17, 17, accent)
    ellipse(draw, 94, 110, 15, 8, fur)
    ellipse(draw, 48, 112, 9, 7, fur)
    ellipse(draw, 70, 115, 10, 7, fur)
    hx, hy = 54, 52
    ellipse(draw, hx + 20, hy - 36, 8, 24, fur)
    ellipse(draw, hx, hy, 32, 28, fur)
    ellipse(draw, hx - 6, hy - 38, 9, 26, fur)
    ellipse(draw, hx - 6, hy - 36, 3, 17, inner)
    ellipse(draw, hx - 9, hy + 12, 15, 11, accent)
    ellipse(draw, hx - 17, hy - 3, 4, 6, DARK)
    ellipse(draw, hx + 7, hy - 4, 5, 6, DARK)
    ellipse(draw, hx - 10, hy + 7, 4, 3, DARK)
    return image.resize((SIZE, SIZE), Image.LANCZOS)


draw_bunny().save(OUT / "pet_bunny.png")
