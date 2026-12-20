"""The program's icon set, from the drawn logo (assets/logo-original.png).

    python tools/make-logo.py        (needs Pillow, numpy, opencv-python)

Not one drawing reduced, as small copies of it turn to mush:
  256 px and up  the whole logo, with the name
  64 and 128     the clapperboard alone, filling the tile
  40 and 48      the same without the three rays, larger
  32 and below   the runner goes too and the play triangle takes the screen
                 (the title bar draws the 32 at 18 points)

Writes assets/logo-*.png, the same files in docs/images, and assets/buzzanimate.ico.
"""
import io
import struct
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
DOCS = ROOT / "docs" / "images"
PNG_SIZES = [512, 256, 128, 64, 48, 32, 16]
ICO_SIZES = [256, 128, 64, 48, 40, 32, 24, 20, 16]

src = Image.open(ASSETS / "logo-original.png").convert("RGB")
W, H = src.size

# The black around the tile becomes see-through, pulled in a little so no dark
# fringe is left on a light taskbar.
KEY = (0, 255, 255)
filled = src.copy()
for corner in [(0, 0), (W - 1, 0), (0, H - 1), (W - 1, H - 1)]:
    ImageDraw.floodfill(filled, corner, KEY, thresh=200)
inside = ~np.all(np.asarray(filled) == KEY, axis=2)
shape = Image.fromarray((inside * 255).astype("uint8"))
shape = shape.filter(ImageFilter.MinFilter(5)).filter(ImageFilter.GaussianBlur(1))
ys, xs = np.where(np.asarray(shape) > 127)
TILE = (xs.min(), ys.min(), xs.max() + 1, ys.max() + 1)
full = src.copy()
full.putalpha(shape)
full = full.crop(TILE).resize((1024, 1024), Image.LANCZOS)
outline = full.getchannel("A")


def without(image, *boxes):
    """The picture with these boxes painted over by what is around them."""
    mask = np.zeros((H, W), "uint8")
    for x0, y0, x1, y1 in boxes:
        mask[y0:y1, x0:x1] = 255
    out = cv2.inpaint(np.asarray(image).copy(), mask, 5, cv2.INPAINT_TELEA)
    soft = cv2.GaussianBlur(out, (0, 0), 14)
    out[mask > 0] = soft[mask > 0]
    return Image.fromarray(out)


def tile(image, cx, cy, side):
    """A square of the picture, cut to the tile's own rounded outline."""
    x, y = round(cx - side / 2), round(cy - side / 2)
    out = image.crop((x, y, x + side, y + side)).resize((1024, 1024), Image.LANCZOS).convert("RGBA")
    out.putalpha(outline)
    return out


NAME = (125, 850, 1130, 1090)
RAYS = (918, 285, 1040, 500)
board = without(src, NAME)
board_bare = without(src, NAME, RAYS)

# The smallest: the screen filled in with its own brown, one big play triangle.
tiny = board_bare.copy()
screen = Image.new("L", (W * 2, H * 2), 0)
ImageDraw.Draw(screen).rounded_rectangle((425 * 2, 455 * 2, 780 * 2, 762 * 2), 30, fill=255)
screen = screen.resize((W, H), Image.LANCZOS).filter(ImageFilter.GaussianBlur(6))
tiny.paste((122, 38, 0), (0, 0), screen)
play = Image.new("L", (W, H), 0)
d = ImageDraw.Draw(play)
tri = [(520, 505), (520, 705), (715, 605)]
d.polygon(tri, fill=255)
d.line(tri + tri[:2], fill=255, width=36, joint="curve")
for x, y in tri:
    d.ellipse((x - 18, y - 18, x + 18, y + 18), fill=255)
tiny.paste((255, 250, 238), (0, 0), play)

with_rays = tile(board, 662, 508, 860)
bare = tile(board_bare, 600, 508, 740)
tiny = tile(tiny, 600, 508, 700)


def at(size):
    art = full if size >= 256 else with_rays if size >= 64 else bare if size > 32 else tiny
    return art.resize((size, size), Image.LANCZOS)


for s in PNG_SIZES:
    for folder in (ASSETS, DOCS):
        at(s).save(folder / f"logo-{s}.png", optimize=True)

blobs = []
for s in ICO_SIZES:
    b = io.BytesIO()
    at(s).save(b, "PNG", optimize=True)
    blobs.append(b.getvalue())
offset = 6 + 16 * len(blobs)
ico = struct.pack("<HHH", 0, 1, len(blobs))
for s, b in zip(ICO_SIZES, blobs):
    ico += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(b), offset)
    offset += len(b)
(ASSETS / "buzzanimate.ico").write_bytes(ico + b"".join(blobs))
print("wrote", PNG_SIZES, "and the .ico with", ICO_SIZES)
