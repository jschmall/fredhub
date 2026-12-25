#!/usr/bin/env python3
"""Makes the heading fonts of the railroad themes (crates/hub/static/vendor/fonts) from the Google Fonts repository.

    uv run --with fonttools==4.60.1 --with brotli==1.1.0 scripts/build-fonts.py

The files in the repository are the result. Run this only to change them. The network is necessary.
Six fonts get one weight (600) and the Latin characters only. Raleway has a reserved font name, so its license does not
permit a changed file with that name: it stays complete, and only the lossless WOFF compression is applied.
"""
import io
import pathlib
import urllib.parse
import urllib.request

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

COMMIT = "ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9"  # github.com/google/fonts
FONTS = {
    "oswald": "Oswald[wght].ttf",
    "archivo": "Archivo[wdth,wght].ttf",
    "michroma": "Michroma-Regular.ttf",
    "robotocondensed": "RobotoCondensed[wght].ttf",
    "montserrat": "Montserrat[wght].ttf",
    "raleway": "Raleway[wght].ttf",
    "opensans": "OpenSans[wdth,wght].ttf",
}
LATIN = [*range(0x20, 0x7F), *range(0xA0, 0x180), *range(0x2010, 0x2015), 0x2018, 0x2019, 0x201C, 0x201D, 0x2026,
         *range(0x2190, 0x2194), 0x2212, 0x2248]
OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/hub/static/vendor/fonts"


def get(folder, name):
    url = f"https://raw.githubusercontent.com/google/fonts/{COMMIT}/ofl/{folder}/{urllib.parse.quote(name)}"
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read()


def small(font):
    if "fvar" in font:
        pins = {a.axisTag: {"wght": 600, "wdth": 100}[a.axisTag] for a in font["fvar"].axes}
        font = instantiateVariableFont(font, pins)
    o = subset.Options()
    o.layout_features = ["kern", "liga", "tnum", "lnum", "mark", "mkmk", "ccmp", "locl"]
    o.name_IDs = ["*"]  # copyright and license stay in the file
    s = subset.Subsetter(o)
    s.populate(unicodes=LATIN)
    s.subset(font)
    return font


def same_data(raw, packed):
    """The packed file has the same tables, byte for byte (only the checksum of the whole file can differ)."""
    a, b = TTFont(io.BytesIO(raw)), TTFont(packed)
    assert a.reader.keys() == b.reader.keys()
    for tag in a.reader.keys():
        x, y = a.reader[tag], b.reader[tag]
        assert (x[:8] + x[12:] == y[:8] + y[12:]) if tag == "head" else x == y, tag


OUT.mkdir(parents=True, exist_ok=True)
for name, file in FONTS.items():
    raw = get(name, file)
    font = TTFont(io.BytesIO(raw), recalcTimestamp=False)
    keep = name == "raleway"
    font = font if keep else small(font)
    font.flavor = "woff" if keep else "woff2"
    path = OUT / f"{name}.{font.flavor}"
    font.save(path, reorderTables=None if keep else True)
    if keep:
        same_data(raw, path)
    (OUT / f"{name}-OFL.txt").write_bytes(get(name, "OFL.txt"))
    print(path.name, path.stat().st_size)
