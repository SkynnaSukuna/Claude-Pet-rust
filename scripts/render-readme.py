"""Compose README previews from the application's own PPM renders.

Windows, Python 3.10+, Pillow 12.3.0. Does not capture or modify the desktop.
Run both Rust examples first; see docs/README.md.
"""
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFont
import argparse
import os

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--input", type=Path, default=ROOT / "target" / "readme-preview")
args = parser.parse_args()
WORK = args.input.resolve()
OUT = ROOT / "docs" / "images"
OUT.mkdir(parents=True, exist_ok=True)
FONTS = Path(os.environ["WINDIR"]) / "Fonts"
BG = (20, 24, 36)
TEXT, MUTED, CORAL = "#f4eee6", "#a9b5c7", "#eaa88b"


def font(size, bold=False):
    return ImageFont.truetype(str(FONTS / ("segoeuib.ttf" if bold else "segoeui.ttf")), size)


def label(draw, xy, value, size=24, fill=TEXT, bold=False):
    draw.text(xy, value, font=font(size, bold), fill=fill)


banner = Image.new("RGB", (1200, 360), BG)
draw = ImageDraw.Draw(banner)
for x, y, s in [(1090, 32, 12), (1130, 54, 8), (774, 254, 10), (820, 304, 6), (1150, 306, 16)]:
    draw.rectangle((x, y, x + s - 1, y + s - 1), fill="#334050")
label(draw, (48, 32), "CLAUDE-PET-RUST", 18, CORAL, True)
label(draw, (43, 64), "clawdpet", 82, TEXT, True)
label(draw, (49, 173), "Маленький компаньон на рабочем столе.", 25)
label(draw, (49, 213), "Играет. Танцует. Встречает каждый сезон.", 25, MUTED)
x = 48
for text in ["Windows 10 / 11 · x64", "4 сезона", "PatPat"]:
    length = draw.textlength(text, font=font(17))
    draw.rounded_rectangle((x, 283, x + length + 28, 322), radius=12, fill="#293242")
    label(draw, (x + 14, 291), text, 17)
    x += length + 42
sprite = Image.open(WORK / "pet" / "wave.ppm").convert("RGB")
bbox = ImageChops.difference(sprite, Image.new("RGB", sprite.size, BG)).getbbox()
sprite = sprite.crop(bbox)
mask = ImageChops.difference(sprite, Image.new("RGB", sprite.size, BG)).convert("L").point(lambda v: 255 if v else 0)
sprite = sprite.resize((sprite.width * 2, sprite.height * 2), Image.Resampling.NEAREST)
mask = mask.resize(sprite.size, Image.Resampling.NEAREST)
banner.paste(sprite, (790, 82), mask)
banner.save(OUT / "banner.png", optimize=True)

seasons = [
    ("winter", "Зима", "Снег, снежки и находки из подарков", "#243546"),
    ("spring", "Весна", "Лепестки, цветы, горка и качели", "#26463f"),
    ("summer", "Лето", "Бассейн, пузыри и яркие игры", "#194950"),
    ("autumn", "Осень", "Кучки листьев и прыжки в них", "#433b36"),
]
gallery = Image.new("RGB", (1200, 756), BG)
draw = ImageDraw.Draw(gallery)
label(draw, (28, 16), "Четыре времени года", 30, TEXT, True)
for i, (key, title, subtitle, color) in enumerate(seasons):
    left, top = 24 + (i % 2) * 588, 76 + (i // 2) * 336
    draw.rounded_rectangle((left, top, left + 563, top + 315), radius=16, fill=color)
    label(draw, (left + 20, top + 14), title, 26, TEXT, True)
    label(draw, (left + 20, top + 54), subtitle, 19, "#d5dfe7")
    scene = Image.open(WORK / "seasons" / (key + ".ppm")).convert("RGB")
    scene = scene.crop((0, 300, 1100, 700)).resize((550, 200), Image.Resampling.NEAREST)
    gallery.paste(scene, (left + 7, top + 104))
gallery.save(OUT / "seasons.png", optimize=True)

frames = []
paths = sorted((WORK / "pet").glob("pat-*.ppm"))
if len(paths) != 40:
    raise ValueError(f"Expected 40 PatPat frames, found {len(paths)}")
for path in paths:
    frame = Image.new("RGB", (400, 380), BG)
    draw = ImageDraw.Draw(frame)
    label(draw, (28, 14), "Ctrl + ЛКМ", 23, CORAL, True)
    pet = Image.open(path).convert("RGB")
    left = (pet.width - 288) // 2
    pet = pet.crop((left, 96, left + 288, 384))
    frame.paste(pet, (56, 44))
    label(draw, (28, 345), "Удерживайте для повторения", 17, MUTED)
    frames.append(frame)
frames[0].save(OUT / "patpat.gif", save_all=True, append_images=frames[1:], duration=40, loop=0, disposal=2, optimize=False)
card = Image.new("RGB", (400, 380), BG)
draw = ImageDraw.Draw(card)
label(draw, (28, 14), "DeepSeek Harness", 23, CORAL, True)
pet = Image.open(WORK / "pet" / "harness.ppm").convert("RGB")
left = (pet.width - 288) // 2
pet = pet.crop((left, 96, left + 288, 384))
card.paste(pet, (56, 44))
label(draw, (28, 345), "Печатает, пока работает модель", 17, MUTED)
card.save(OUT / "harness.png", optimize=True)
Image.open(WORK / "pet" / "update.ppm").convert("RGB").save(OUT / "update.png", optimize=True)
print("README previews composed in", OUT)
