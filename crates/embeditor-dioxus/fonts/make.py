"""Makes the editor's fonts from parts of others.

    pip install fonttools brotli
    python make.py

Google Sans Code has no Greek and few mathematical symbols, so those come from
Noto Sans Mono, and `∑∏∫`, which that lacks, from Roboto Mono. Some of Noto's
symbols are two or three columns wide. Those come from DejaVu Sans Mono or, if
it lacks them, JuliaMono, as do any that the others lack: all of their
characters are one column wide. Letters in all but DejaVu have the same width,
and DejaVu's are adjusted.

Google Sans Code also has an italic and a bold, for some kinds of tokens. The
browser slants or thickens the others by itself, which doesn't make them wider.
"""

import re
import urllib.parse
import urllib.request
import zipfile
from io import BytesIO
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

# A commit, so that the results stay the same.
SOURCE = (
    "https://raw.githubusercontent.com/google/fonts/"
    "9e108e1439daa51f8dddeb8834e9617816b50c01/ofl/"
)
DEJAVU = (
    "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/"
    "version_2_37/dejavu-fonts-ttf-2.37.zip"
)
JULIA = (
    "https://raw.githubusercontent.com/cormullion/juliamono/"
    "5c85612615eb521dde5976b032ac259dd976387c/"
)
HERE = Path(__file__).parent
WIDTH = 0.6  # of a character, relative to the font's size

# Greek, super- and subscripts, letterlike symbols, number forms, arrows,
# mathematical operators, technical symbols, boxes and shapes, miscellaneous
# symbols, more mathematical symbols and arrows, and double-struck letters and
# digits.
SYMBOLS = [
    *range(0x370, 0x400),
    *range(0x1D2C, 0x1D6B),
    *range(0x2070, 0x20A0),
    *range(0x2100, 0x2400),
    *range(0x2500, 0x2670),
    *range(0x27C0, 0x2800),
    *range(0x2900, 0x2B00),
    *range(0x1D538, 0x1D56C),
    *range(0x1D7D8, 0x1D7E2),
    *map(ord, "†‡✓ᶜᶠʰʲˡʳˢʷˣʸᶻⱼⱽ"),
    ord("א"),  # as a symbol, not for Hebrew
]


def fetch(url):
    with urllib.request.urlopen(url) as reply:
        return reply.read()


def google(path, weight=400):
    """One weight of a font in Google's collection, and its license."""
    font = TTFont(BytesIO(fetch(SOURCE + urllib.parse.quote(path))))
    axes = {"wght": weight, "wdth": 100}
    present = {axis.axisTag for axis in font["fvar"].axes}
    font = instantiateVariableFont(font, {k: v for k, v in axes.items() if k in present})
    return font, fetch(SOURCE + path.split("/")[0] + "/OFL.txt")


def dejavu():
    files = zipfile.ZipFile(BytesIO(fetch(DEJAVU)))
    read = lambda name: files.read(f"dejavu-fonts-ttf-2.37/{name}")
    font = TTFont(BytesIO(read("ttf/DejaVuSansMono.ttf")))
    width = round(WIDTH * font["head"].unitsPerEm)
    metrics = font["hmtx"].metrics
    for glyph, (advance, bearing) in metrics.items():
        metrics[glyph] = (width if advance else 0, bearing)
    return font, read("LICENSE")


def julia():
    font = TTFont(BytesIO(fetch(JULIA + "JuliaMono-Regular.ttf")))
    # Its license doesn't let other versions use its name.
    for record in font["name"].names:
        if record.nameID in (1, 3, 4, 6, 16):
            record.string = "embeditor-more"
    return font, fetch(JULIA + "LICENSE")


def characters(font):
    return set(font.getBestCmap())


def wide(font):
    """The characters of more than one column."""
    limit = 1.5 * WIDTH * font["head"].unitsPerEm
    return {c for c, glyph in font.getBestCmap().items() if font["hmtx"][glyph][0] > limit}


def save(name, source, chars):
    """Save the part of a font with these characters."""
    font, license = source
    options = Options()
    options.flavor = "woff2"
    # Not the ligatures: the caret must be able to go between any two characters.
    options.layout_features = ["ccmp", "locl", "mark", "mkmk"]
    # Without hints, some Linux settings make some symbols a pixel narrower.
    options.hinting = True
    # Only the characters asked for, not their mirror images too.
    options.bidi_closure = False
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=chars)
    subsetter.subset(font)
    font.flavor = "woff2"
    font.save(HERE / f"{name}.woff2")
    (HERE / f"{name}-LICENSE.txt").write_bytes(license)
    size = (HERE / f"{name}.woff2").stat().st_size
    print(f"{name}: {len(chars)} characters, {len(wide(font))} wide, {size} bytes")


code = google("googlesanscode/GoogleSansCode[wght].ttf")
italic = google("googlesanscode/GoogleSansCode-Italic[wght].ttf")
bold = google("googlesanscode/GoogleSansCode[wght].ttf", 700)
noto = google("notosansmono/NotoSansMono[wdth,wght].ttf")
roboto = google("robotomono/RobotoMono[wght].ttf")
narrow = dejavu()
more = julia()

in_code = characters(code[0])
assert in_code <= characters(italic[0]) & characters(bold[0])
in_sums = set(map(ord, "∑∏∫"))
in_narrow = characters(narrow[0]) & set(SYMBOLS)
in_symbols = characters(noto[0]) & set(SYMBOLS) - in_code - wide(noto[0])
in_narrow -= in_code | in_symbols | in_sums
in_more = characters(more[0]) & set(SYMBOLS) - in_code - in_symbols - in_sums - in_narrow

# The characters that can be entered by name.
names = (HERE / "../../embeditor-core/src/names.rs").read_text()
named = {ord(c) for c in re.findall(r"^    \(\"[^\"]+\", '(.)'\),$", names, re.MULTILINE)}
missing = named - in_code - in_symbols - in_sums - in_narrow - in_more
assert named and not missing, "Not in the fonts: " + "".join(map(chr, missing))

save("code", code, in_code)
save("code-italic", italic, in_code)
save("code-bold", bold, in_code)
save("symbols", noto, in_symbols)
save("sums", roboto, in_sums)
save("narrow", narrow, in_narrow)
save("more", more, in_more)
