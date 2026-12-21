"""The program's icon set, from the drawn logo (assets/logo-original.png).

    python tools/make-logo.py        (needs Pillow, numpy, opencv-python)

Not one drawing reduced, as the name cannot be read in a small copy:
  256 px and up  the whole logo, with the name
  40 to 128      the B mark alone, filling the tile
  32 and below   the same without the three rays, larger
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


# The mark: what is lighter than the orange, above the name. Its largest piece is
# the B; the other three are the rays.
NAME_TOP = 665
light = np.clip((np.asarray(src)[..., 1].astype(float) - 95) / 30, 0, 1)
light[NAME_TOP:] = 0
light[~inside] = 0
_, pieces, stats, _ = cv2.connectedComponentsWithStats((light > 0.02).astype("uint8"))
order = 1 + np.argsort(-stats[1:, cv2.CC_STAT_AREA])
B, RAYS = order[:1], order[1:4]

# A clean tile in the logo's own orange, to set the mark on.
t = np.linspace(0, 1, 1024)[:, None, None]
ground = np.array([255.0, 92, 0]) * (1 - t) + np.array([246.0, 72, 0]) * t
ground = Image.fromarray(np.broadcast_to(ground, (1024, 1024, 3)).round().astype("uint8"))


def mark_tile(keep, fill):
    """The chosen pieces of the mark, centred on the tile, `fill` of its width."""
    alpha = np.where(np.isin(pieces, keep), light, 0)
    ys, xs = np.where(alpha > 0)
    mark = src.copy()
    mark.putalpha(Image.fromarray((alpha * 255).astype("uint8")))
    mark = mark.crop((xs.min() - 2, ys.min() - 2, xs.max() + 3, ys.max() + 3))
    k = fill * 1024 / max(mark.size)
    mark = mark.resize((round(mark.width * k), round(mark.height * k)), Image.LANCZOS)
    out = ground.convert("RGBA")
    out.alpha_composite(mark, ((1024 - mark.width) // 2, (1024 - mark.height) // 2))
    out.putalpha(outline)
    return out


with_rays = mark_tile([*B, *RAYS], 0.74)
bare = mark_tile(B, 0.78)


def at(size):
    art = full if size >= 256 else with_rays if size > 32 else bare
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
