#!/usr/bin/env python3
"""Rasterise the emoji the keyboard offers from Noto Color Emoji (SIL Open Font License 1.1: OFL-NotoEmoji.txt) into src/emoji.bin: for each character of
`EMOJI` in src/emoji.rs, in order, 48 x 48 pixels of straight RGBA. Needs Pillow and the font. Run from anywhere: python3 -I tools/mkemoji.py [FONT]."""
import os
import re
import sys
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONT = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"
SIDE = 48

src = open(os.path.join(HERE, "..", "src", "emoji.rs"), encoding="utf-8").read()
chars = re.search(r'pub const EMOJI: &str = "([^"]+)";', src).group(1)
font = ImageFont.truetype(FONT, 109)  # the size of the font's own bitmaps
out = bytearray()
for c in chars:
    im = Image.new("RGBA", (160, 160), (0, 0, 0, 0))
    ImageDraw.Draw(im).text((12, 12), c, font=font, embedded_color=True)
    box = im.getbbox()
    assert box, f"no picture for {c!r}"
    cut = im.crop(box)
    side = max(cut.size)
    square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    square.paste(cut, ((side - cut.width) // 2, (side - cut.height) // 2))
    out += square.convert("RGBa").resize((SIDE, SIDE), Image.LANCZOS).convert("RGBA").tobytes()
open(os.path.join(HERE, "..", "src", "emoji.bin"), "wb").write(out)
print(len(chars), "emoji,", len(out), "bytes")
