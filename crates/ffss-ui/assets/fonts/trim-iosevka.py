#!/usr/bin/env python3
"""Makes Iosevka-Trimmed.ttf from Iosevka-Regular.ttf of an Iosevka release.

    pip install fonttools
    python3 trim-iosevka.py path/to/Iosevka-Regular.ttf Iosevka-Trimmed.ttf

Every character stays. What goes is what the app never draws: the
ligatures and the alternate shapes of letters (most of the file), and
the hinting instructions, since egui hints fonts itself. Without the
ligatures a file name with -> or != in it is drawn as it is written.
"""

import sys

from fontTools import subset
from fontTools.ttLib import TTFont

source, target = sys.argv[1:3]
font = TTFont(source)
options = subset.Options()
options.hinting = False
# Kerning, marks on letters and composed characters only.
options.layout_features = ["kern", "mark", "mkmk", "ccmp", "locl"]
options.name_IDs = ["*"]
options.notdef_outline = True
options.glyph_names = False
subsetter = subset.Subsetter(options)
subsetter.populate(unicodes=list(font.getBestCmap().keys()))
subsetter.subset(font)
font.save(target)
