# Fonts

The fonts the app comes with, beside egui's own. Each is under the SIL
Open Font License 1.1, and its copyright notice and licence are in the
`OFL-*.txt` file named here. `tools/third-party.py` puts them into the
list that Help > Licences shows.

## Terminus (`TerminusTTF.ttf`, `OFL-Terminus.txt`)

Terminus TTF 4.49.3 by Tilman Blumenbach, the TrueType version of Terminus
Font by Dimitar Toshkov Zhekov. It is included unmodified; Terminus TTF
adds Copyright (C) 2023 Tilman Blumenbach under the same licence.

Upstream: https://files.ax86.net/terminus-ttf/ and
https://terminus-font.sourceforge.net/

The app draws Terminus from the bitmaps embedded in this file (12, 14, 16,
18, 20, 22, 24, 28 and 32 pixels), so its text has no anti-aliasing.

## Iosevka (`Iosevka-Trimmed.ttf`, `OFL-Iosevka.txt`)

Iosevka Regular 34.9.1 by Renzhi Li (Belleve Invis), **modified**: made
smaller with `trim-iosevka.py`, from 11.6 MB to 1.0 MB. Every character
is kept. The ligatures, the alternate shapes of letters and the hinting
instructions are taken out. Iosevka reserves no font name, so the trimmed
file keeps the name; it stays under the same licence.

Upstream: https://github.com/be5invis/Iosevka

To take a newer release, run the script on its `Iosevka-Regular.ttf` and
change the version here and in `tools/third-party.py`.

## IBM Plex (`IBMPlexSans-Regular.ttf`, `IBMPlexMono-Regular.ttf`, `OFL-IBMPlex.txt`)

IBM Plex Sans 1.1.0 and IBM Plex Mono 2.5.0 by IBM Corp., both
**unmodified**. They have to stay so: the licence reserves the name
"Plex", and a changed file may not carry it.

Upstream: https://github.com/IBM/plex
