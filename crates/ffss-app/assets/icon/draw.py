#!/usr/bin/env python3
"""Draws icon.png, the artwork of ffss's icon: two folders, one behind the
other, on a squircle in the blue of the app's accent. Run make.sh after it
to make the files the build embeds. Needs Pillow."""
from PIL import Image, ImageDraw

SIZE = 1024
SCALE = 4  # drawn larger and scaled down, for smooth edges
S = SIZE * SCALE


def rounded(draw, box, radius, fill):
    draw.rounded_rectangle([c * SCALE for c in box], radius * SCALE, fill=fill)


def folder(draw, x, y, w, h, back, front):
    """A folder with its tab at the top left: the back, then the front."""
    tab_w, tab_h = w * 0.42, h * 0.16
    rounded(draw, (x, y, x + tab_w, y + tab_h * 2.2), 34, back)
    rounded(draw, (x, y + tab_h, x + w, y + h), 44, back)
    rounded(draw, (x, y + tab_h * 2.1, x + w, y + h), 44, front)


image = Image.new("RGBA", (S, S), (0, 0, 0, 0))
draw = ImageDraw.Draw(image)
rounded(draw, (80, 80, 944, 944), 200, (38, 44, 56, 255))
folder(draw, 330, 250, 480, 380, (78, 108, 160, 255), (104, 140, 200, 255))
folder(draw, 214, 400, 480, 380, (224, 164, 58, 255), (246, 196, 88, 255))
image.resize((SIZE, SIZE), Image.LANCZOS).save("icon.png")
