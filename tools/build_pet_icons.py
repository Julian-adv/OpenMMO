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
    image = Image.new("RGBA", (SIZE * SCALE, SIZE * SCALE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for side in (-1, 1):
        x = 64 + side * 30
        if look["ears"] == "floppy":
            ellipse(draw, 64 + side * 38, 66, 12, 26, look["inner"])
        elif look["ears"] == "pointed":
            polygon(draw, [(x - 16, 48), (x + side * 6, 14), (x + 16, 48)], look["fur"])
            polygon(draw, [(x - 7, 44), (x + side * 4, 26), (x + 8, 44)], look["inner"])
        else:
            ellipse(draw, 64 + side * 17, 32, 10, 28, look["fur"])
            ellipse(draw, 64 + side * 17, 34, 4, 18, look["inner"])
    ellipse(draw, 64, 76, 38, 34, look["fur"])
    ellipse(draw, 64, 90, 19, 15, look["accent"])
    for side in (-1, 1):
        ellipse(draw, 64 + side * 16, 68, 5, 6, DARK)
    ellipse(draw, 64, 84, 5, 4, DARK)
    return image.resize((SIZE, SIZE), Image.LANCZOS)


for name, look in PETS.items():
    draw_pet(look).save(OUT / f"{name}.png")
