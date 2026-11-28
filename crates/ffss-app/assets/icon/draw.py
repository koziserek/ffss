#!/usr/bin/env python3
"""Draws the artwork of ffss's icon: a window split into three panes, the
places, the files and a terminal with its prompt, on a dark squircle. The
colours are the app's own: the blue of the selection, the amber of a
folder, and the greys of the dark theme.

It writes three files from one list of shapes each:

  icon.svg        the drawing as vectors, for anything that wants them
  icon.png        the same at 1024 px, which make.sh makes the larger sizes from
  icon-small.png  a plainer drawing for 32 px and under: no prompt, and
                  every edge on a whole pixel at 16 px

Run make.sh after it to make the files the build embeds. Needs Pillow."""
from PIL import Image, ImageDraw

SIZE = 1024
SCALE = 4  # drawn larger and scaled down, for smooth edges

GROUND = ("#2d3443", "#1f242e")  # the squircle, from its top to its bottom
PLACES, FILES, TERMINAL, PROMPT = "#4a5873", "#719ce0", "#f0c060", "#3a2c0c"

# A shape is ("rect", x, y, width, height, radius, fill), where the fill is
# one colour or a pair that runs from the top to the bottom, or
# ("line", points, width, colour), drawn with round ends and corners.
FULL = [
    ("rect", 100, 100, 824, 824, 186, GROUND),
    ("rect", 232, 232, 168, 560, 40, PLACES),
    ("rect", 432, 232, 360, 336, 40, FILES),
    ("rect", 432, 600, 360, 192, 40, TERMINAL),
    ("line", [(492, 656), (536, 696), (492, 736)], 26, PROMPT),
    ("line", [(572, 736), (636, 736)], 26, PROMPT),
]

# At 16 px one pixel is 64 units, so every number here is a multiple of 64
# but the radius of a pane.
SMALL = [
    ("rect", 64, 64, 896, 896, 192, GROUND),
    ("rect", 192, 192, 192, 640, 32, PLACES),
    ("rect", 448, 192, 384, 384, 32, FILES),
    ("rect", 448, 640, 384, 192, 32, TERMINAL),
]


def rgb(colour):
    return tuple(int(colour[i : i + 2], 16) for i in (1, 3, 5))


def png(shapes, path):
    side = SIZE * SCALE
    image = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for shape in shapes:
        if shape[0] == "rect":
            _, x, y, w, h, r, fill = shape
            box = [v * SCALE for v in (x, y, x + w, y + h)]
            if isinstance(fill, tuple):
                top, bottom = rgb(fill[0]), rgb(fill[1])
                ramp = Image.new("RGBA", (1, h))
                for row in range(h):
                    at = row / (h - 1)
                    mixed = [round(a + (b - a) * at) for a, b in zip(top, bottom)]
                    ramp.putpixel((0, row), (*mixed, 255))
                ramp = ramp.resize((w * SCALE, h * SCALE), Image.BILINEAR)
                mask = Image.new("L", (side, side), 0)
                ImageDraw.Draw(mask).rounded_rectangle(box, r * SCALE, fill=255)
                image.paste(ramp, (x * SCALE, y * SCALE), mask.crop(box))
            else:
                draw.rounded_rectangle(box, r * SCALE, fill=fill)
        else:
            _, points, width, colour = shape
            points = [(x * SCALE, y * SCALE) for x, y in points]
            draw.line(points, fill=colour, width=width * SCALE, joint="curve")
            half = width * SCALE / 2
            for x, y in points:
                draw.ellipse((x - half, y - half, x + half, y + half), fill=colour)
    image.resize((SIZE, SIZE), Image.LANCZOS).save(path)


def svg(shapes, path):
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}">']
    for shape in shapes:
        if shape[0] == "rect":
            _, x, y, w, h, r, fill = shape
            if isinstance(fill, tuple):
                out.append(
                    '  <linearGradient id="ground" x1="0" y1="0" x2="0" y2="1">'
                    f'<stop offset="0" stop-color="{fill[0]}"/>'
                    f'<stop offset="1" stop-color="{fill[1]}"/></linearGradient>'
                )
                fill = "url(#ground)"
            out.append(f'  <rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}"/>')
        else:
            _, points, width, colour = shape
            d = "M" + " L".join(f"{x} {y}" for x, y in points)
            out.append(
                f'  <path d="{d}" fill="none" stroke="{colour}" stroke-width="{width}"'
                ' stroke-linecap="round" stroke-linejoin="round"/>'
            )
    out.append("</svg>")
    with open(path, "w") as file:
        file.write("\n".join(out) + "\n")


svg(FULL, "icon.svg")
png(FULL, "icon.png")
png(SMALL, "icon-small.png")
