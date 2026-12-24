#!/usr/bin/env python3
"""Makes the fonts of the desktop app, and the names of its icons.

Needs fonttools (`pip install fonttools`) and three unpacked npm packages:

    npm pack @expo-google-fonts/inter @expo-google-fonts/fira-code @tabler/icons-webfont

    tools/app-assets.py <inter> <fira-code> <icons-webfont>

Each argument is the `package` folder of one of them. Run it again after changing the list of icons.
"""

import re
import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter, load_font, save_font

APP = Path(__file__).resolve().parent.parent / "crates" / "bruno-app"

# Latin with all accents, Greek, Cyrillic, punctuation, currencies, arrows, mathematics and shapes.
TEXT = [(0x20, 0x24F), (0x250, 0x2FF), (0x300, 0x36F), (0x370, 0x52F), (0x1E00, 0x1FFF), (0x2000, 0x206F),
        (0x2070, 0x20BF), (0x2100, 0x218F), (0x2190, 0x21FF), (0x2200, 0x22FF), (0x2300, 0x23FF), (0x2500, 0x25FF),
        (0xFB00, 0xFB06), (0xFFFD, 0xFFFD)]

ICONS = """
adjustments-horizontal alert-circle alert-triangle api app-window arrow-back-up arrow-down arrow-left arrow-right
arrow-up arrow-up-right arrows-diagonal arrows-sort ban bolt book box braces bug category certificate check checks
chevron-down chevron-left chevron-right chevron-up chevrons-right circle-check circle-plus circle-x clipboard clock
cloud-download code cookie copy cut database device-desktop device-floppy dots dots-vertical download edit eraser
external-link eye eye-off file file-alert file-code file-export file-import file-text filter folder folder-open
folder-plus forms git-branch grip-vertical help help-circle history home info-circle key layout-bottombar layout-columns
layout-rows layout-sidebar letter-case link list loader-2 lock lock-open menu-2 minus moon network note package palette
pencil photo player-play player-stop plug plus refresh regex reload run search select send server settings shield-check
shield-lock sort-ascending-letters sort-descending-letters square square-check stack sun switch-horizontal table tag
terminal-2 text-wrap tool trash typography unlink upload user users variable wand window world x zoom-in
zoom-out
""".split()


def subset(source, target, characters, features):
    options = Options()
    options.layout_features = features
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
    options.notdef_outline = True
    options.hinting = False
    font = load_font(source, options)
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=characters)
    subsetter.subset(font)
    save_font(font, target, options)
    print(f"{target.name}: {target.stat().st_size // 1024} KB")


def main(inter, fira, icons):
    assets = APP / "assets"
    text = [c for start, end in TEXT for c in range(start, end + 1)]
    for name, folder in [("Inter_400Regular", "400Regular"), ("Inter_600SemiBold", "600SemiBold")]:
        subset(inter / folder / f"{name}.ttf", assets / f"{name.replace('_400', '-').replace('_600', '-')}.ttf", text, ["kern", "mark", "mkmk", "ccmp"])
    subset(fira / "400Regular" / "FiraCode_400Regular.ttf", assets / "FiraCode-Regular.ttf", text, ["mark", "mkmk", "ccmp"])

    css = (icons / "dist" / "tabler-icons.css").read_text()
    codes = dict(re.findall(r'\.ti-([a-z0-9-]+):before\s*{\s*content:\s*"\\([0-9a-f]+)"', css))
    missing = [name for name in ICONS if name not in codes]
    if missing:
        sys.exit(f"No such icons: {' '.join(missing)}")
    chosen = {name: int(codes[name], 16) for name in sorted(ICONS)}
    subset(icons / "dist" / "fonts" / "tabler-icons-300.ttf", assets / "tabler-icons.ttf", list(chosen.values()), [])
    lines = ["//! The icons in `assets/tabler-icons.ttf`. Made by `tools/app-assets.py`.", ""]
    for name, code in chosen.items():
        lines.append(f"pub const {name.upper().replace('-', '_')}: &str = \"\\u{{{code:x}}}\";")
    (APP / "src" / "icons.rs").write_text("\n".join(lines) + "\n")
    print(f"icons.rs: {len(chosen)} icons")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*map(Path, sys.argv[1:]))
