"""Draws Nordath Control's icon: the wordmark letters "N" and "ctrl" in Plus Jakarta Sans Bold, white on the dark tile (Nordath's logo rules:
white on dark, never recoloured, stretched or redrawn, clear space of half the logo's height). The smallest size (16 px) carries the N alone,
as Nordath's own app icon does. Needs the font: pass its path, e.g. `python3 tools/make_icon.py PlusJakartaSans-Bold.ttf`
(open source, SIL OFL: https://github.com/tokotype/PlusJakartaSans). Rebuilds assets/nordath-control-icon.png and rust/crates/control/assets/app.{png,ico}."""
import io
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

SIZE, SS = 1024, 2
GRAPHITE, WHITE = (27, 27, 27, 255), (255, 255, 255, 255)
CLEAR = (0, 0, 0, 0)
LOGO = "N ctrl"
MIN_FULL = 20  # from this size the whole logo; at 16 px the N alone (the letters would be a smear)


def draw(font_path: str, text: str, size: int = SIZE) -> Image.Image:
    """The tile at `size` pixels with `text` centred in it: the text takes at most 62% of the width, so the clear space is more than half its height."""
    n = size * SS
    tile = Image.new("RGBA", (n, n), CLEAR)
    d = ImageDraw.Draw(tile)
    d.rounded_rectangle([0, 0, n - 1, n - 1], radius=232 * n / 1024, fill=GRAPHITE)
    # the text takes 62% of the width (clear space of over half its height); on small tiles, where every pixel counts, a little more
    share = 0.40 if len(text) == 1 else (0.62 if size >= 64 else 0.90)
    px = 100
    for _ in range(30):
        box = ImageFont.truetype(font_path, px).getbbox(text, anchor="ls")
        px = int(px * (n * share) / (box[2] - box[0]))
    font = ImageFont.truetype(font_path, px)
    box = font.getbbox(text, anchor="ls")
    cap = -ImageFont.truetype(font_path, px).getbbox("N", anchor="ls")[1]
    d.text(((n - (box[2] - box[0])) / 2 - box[0], n / 2 + cap / 2), text, font=font, fill=WHITE, anchor="ls")
    return tile.resize((size, size), Image.LANCZOS)


def ico(frames: list[Image.Image]) -> bytes:
    """An .ico of PNG frames (each size has its own drawing, which Pillow's writer cannot do)."""
    blobs = []
    for f in frames:
        b = io.BytesIO()
        f.save(b, "PNG")
        blobs.append(b.getvalue())
    out = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    for f, b in zip(frames, blobs):
        w = 0 if f.width >= 256 else f.width
        out += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(b), offset)
        offset += len(b)
    return out + b"".join(blobs)


if __name__ == "__main__":
    font = sys.argv[1]
    full = draw(font, LOGO)
    full.save("rust/crates/control/assets/app.png")
    full.resize((512, 512), Image.LANCZOS).save("assets/nordath-control-icon.png")
    frames = [draw(font, "N" if s < MIN_FULL else LOGO, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)]
    open("rust/crates/control/assets/app.ico", "wb").write(ico(frames))
