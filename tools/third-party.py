#!/usr/bin/env python3
"""Writes crates/ffss-app/third-party.json: the components compiled into
ffss, each with its licence and licence texts.

    tools/third-party.py           write the file
    tools/third-party.py --check   fail when the file is out of date

Run it after a change to Cargo.lock or to the fonts. The components are
the ones the program is built from on the systems ffss is released for,
and the fonts it comes with: build tools and test-only crates are left
out.
The texts come from the crates' own files, as cargo downloaded them. A
crate published without one gets the standard text of each licence it
names, from tools/licences.
"""

import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates", "ffss-app", "third-party.json")
STANDARD = os.path.join(ROOT, "tools", "licences")
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-gnu",
    "aarch64-apple-darwin",
    "aarch64-linux-android",
]
PROGRAMS = ["ffss-app", "ffss-android"]
# Files of a crate that hold licence terms or the notices they ask to keep.
TEXT_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense|patents)", re.I)


def metadata(target):
    out = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def shipped(meta):
    """Ids of the packages the programs are built from: everything reached
    through normal dependencies, not build or dev ones."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    names = {p["id"]: p["name"] for p in meta["packages"]}
    todo = [i for i in meta["workspace_members"] if names[i] in PROGRAMS]
    seen = set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        for dep in nodes[i]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return seen


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().replace("\r\n", "\n").strip()


def texts_of(package):
    """The licence files of a package, as (file name, text), sorted. Fonts
    a crate carries have theirs in its fonts folder, and other data in
    its assets folder."""
    folder = os.path.dirname(package["manifest_path"])
    found = []
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if TEXT_FILE.match(name) and os.path.isfile(path):
            text = read(path)
            if text:
                found.append((name, text))
    fonts = os.path.join(folder, "fonts")
    if os.path.isdir(fonts):
        for name in sorted(os.listdir(fonts)):
            if name.endswith(".txt"):
                found.append((f"fonts/{name}", read(os.path.join(fonts, name))))
    # Data a crate carries (fonts, tables) has the terms it came with in
    # its assets folder: hayro's fonts from PDFium, its tables from Adobe.
    assets = os.path.join(folder, "assets")
    if os.path.isdir(assets):
        for name in sorted(os.listdir(assets)):
            path = os.path.join(assets, name)
            if TEXT_FILE.match(name) and os.path.isfile(path):
                text = read(path)
                if text:
                    found.append((f"assets/{name}", text))
    return found


def standard_texts(package):
    """For a crate without a licence file: the standard text of every
    licence its expression names, with the crate's authors in the MIT one."""
    found = []
    authors = ", ".join(package.get("authors") or []) or f"the {package['name']} authors"
    for spdx in sorted(set(re.findall(r"[A-Za-z0-9][A-Za-z0-9.+-]*", package.get("license") or ""))):
        path = os.path.join(STANDARD, spdx + ".txt")
        if os.path.isfile(path):
            found.append((f"{spdx} (standard text)", read(path).replace("{authors}", authors)))
    return found


def fonts():
    """The fonts the app itself bundles, in crates/ffss-ui/assets/fonts."""
    folder = os.path.join(ROOT, "crates", "ffss-ui", "assets", "fonts")
    plex = read(os.path.join(folder, "OFL-IBMPlex.txt"))
    return [
        ({
            "name": "IBM Plex Mono",
            "version": "2.5.0",
            "license": "OFL-1.1",
            "authors": ["IBM Corp."],
            "repository": "https://github.com/IBM/plex",
        }, [("OFL-IBMPlex.txt", plex)]),
        ({
            "name": "IBM Plex Sans",
            "version": "1.1.0",
            "license": "OFL-1.1",
            "authors": ["IBM Corp."],
            "repository": "https://github.com/IBM/plex",
        }, [("OFL-IBMPlex.txt", plex)]),
        ({
            "name": "Iosevka",
            "version": "34.9.1, trimmed",
            "license": "OFL-1.1",
            "authors": ["Renzhi Li (Belleve Invis)"],
            "repository": "https://github.com/be5invis/Iosevka",
        }, [("OFL-Iosevka.txt", read(os.path.join(folder, "OFL-Iosevka.txt")))]),
        ({
            "name": "Symbols Nerd Font Mono",
            "version": "3.4.0",
            "license": "OFL-1.1 AND MIT",
            "authors": ["Ryan L McIntyre", "the Nerd Fonts contributors"],
            "repository": "https://github.com/ryanoasis/nerd-fonts",
        }, [("LICENSE-NerdFonts.txt", read(os.path.join(folder, "LICENSE-NerdFonts.txt")))]),
        ({
            "name": "Terminus TTF",
            "version": "4.49.3",
            "license": "OFL-1.1",
            "authors": ["Dimitar Toshkov Zhekov", "Tilman Blumenbach"],
            "repository": "https://files.ax86.net/terminus-ttf/",
        }, [("OFL-Terminus.txt", read(os.path.join(folder, "OFL-Terminus.txt")))]),
    ]


def build():
    packages = {}
    for target in TARGETS:
        meta = metadata(target)
        ours = set(meta["workspace_members"])
        by_id = {p["id"]: p for p in meta["packages"]}
        for i in shipped(meta) - ours:
            p = by_id[i]
            packages[(p["name"], p["version"])] = p

    entries = []
    for (name, version), p in packages.items():
        found = texts_of(p) or standard_texts(p)
        entries.append(({
            "name": name,
            "version": version,
            "license": p.get("license") or "see the licence text",
            "authors": p.get("authors") or [],
            "repository": p.get("repository") or p.get("homepage") or "",
        }, found))
    entries.extend(fonts())
    entries.sort(key=lambda e: (e[0]["name"].lower(), e[0]["version"]))

    texts, index, components, without = [], {}, [], []
    for component, found in entries:
        refs = []
        for file, text in found:
            if text not in index:
                index[text] = len(texts)
                texts.append(text)
            refs.append({"file": file, "text": index[text]})
        if not refs:
            without.append(f"{component['name']} {component['version']}")
        components.append({**component, "texts": refs})
    if without:
        sys.exit("no licence text for: " + ", ".join(without))
    return json.dumps({"components": components, "texts": texts}, ensure_ascii=False, indent=0) + "\n"


def main():
    new = build()
    if "--check" in sys.argv[1:]:
        old = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if old != new:
            sys.exit("crates/ffss-app/third-party.json is out of date: run tools/third-party.py")
        return
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(new)
    data = json.loads(new)
    print(f"{len(data['components'])} components, {len(data['texts'])} licence texts")


if __name__ == "__main__":
    main()
