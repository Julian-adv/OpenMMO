"""Draws the pet item icons (doc/assets/items.md). Run from the repo root."""

from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 128
SCALE = 4
OUT = Path("client/public/items/objects")
DARK = "#231c1a"

PETS = {
    "pet_puppy": {"fur": "#c58a4c", "accent": "#f2e3c6", "inner": "#8a5a2c", "ears": "floppy"},
    "pet_kitten": {"fur": "#8c9098", "accent": "#f3f1ec", "inner": "#e7a9b0", "ears": "pointed"},
    "pet_bunny": {"fur": "#efe9df", "accent": "#ffffff", "inner": "#eeb3bb", "ears": "long"},
}


def ellipse(draw, cx, cy, rx, ry, fill):
    box = [(cx - rx) * SCALE, (cy - ry) * SCALE, (cx + rx) * SCALE, (cy + ry) * SCALE]
    draw.ellipse(box, fill=fill, outline=DARK, width=SCALE * 2)


def polygon(draw, points, fill):
    draw.polygon([(x * SCALE, y * SCALE) for x, y in points], fill=fill, outline=DARK, width=SCALE * 2)


def draw_pet(look):
    """Seated pet in a raised three-quarter view, turned toward the viewer's left."""
    image = Image.new("RGBA", (SIZE * SCALE, SIZE * SCALE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    fur, accent, inner = look["fur"], look["accent"], look["inner"]
    if look["ears"] == "long":
        ellipse(draw, 104, 96, 10, 10, accent)
    else:
        ellipse(draw, 104, 100, 14, 7, fur)
    ellipse(draw, 76, 88, 34, 28, fur)
    ellipse(draw, 62, 96, 17, 17, accent)
    ellipse(draw, 94, 110, 15, 8, fur)
    ellipse(draw, 48, 112, 9, 7, fur)
    ellipse(draw, 70, 115, 10, 7, fur)
    hx, hy = 54, 52
    if look["ears"] == "floppy":
        ellipse(draw, hx + 30, hy - 2, 9, 20, inner)
    elif look["ears"] == "pointed":
        polygon(draw, [(hx + 8, hy - 22), (hx + 30, hy - 44), (hx + 32, hy - 10)], fur)
    else:
        ellipse(draw, hx + 20, hy - 36, 8, 24, fur)
    ellipse(draw, hx, hy, 32, 28, fur)
    if look["ears"] == "floppy":
        ellipse(draw, hx - 30, hy + 4, 9, 20, inner)
    elif look["ears"] == "pointed":
        polygon(draw, [(hx - 30, hy - 10), (hx - 22, hy - 46), (hx - 2, hy - 24)], fur)
        polygon(draw, [(hx - 24, hy - 16), (hx - 20, hy - 36), (hx - 9, hy - 23)], inner)
    else:
        ellipse(draw, hx - 6, hy - 38, 9, 26, fur)
        ellipse(draw, hx - 6, hy - 36, 3, 17, inner)
    ellipse(draw, hx - 9, hy + 12, 15, 11, accent)
    ellipse(draw, hx - 17, hy - 3, 4, 6, DARK)
    ellipse(draw, hx + 7, hy - 4, 5, 6, DARK)
    ellipse(draw, hx - 10, hy + 7, 4, 3, DARK)
    return image.resize((SIZE, SIZE), Image.LANCZOS)


for name, look in PETS.items():
    draw_pet(look).save(OUT / f"{name}.png")
