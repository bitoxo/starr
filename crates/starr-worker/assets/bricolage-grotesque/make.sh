#!/usr/bin/env bash
# Makes covers.ttf, the typeface of the mix covers, from the variable font the
# web app ships (@fontsource-variable/bricolage-grotesque 5.3.0): one weight
# and width, and only the characters covers use.
# Needs `just web-install` and `pip install fonttools==4.51.0 brotli`.
# Takes another directory with the package's font files as its argument.
set -euo pipefail
cd "$(dirname "$0")"
export SOURCE_DATE_EPOCH=0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fonts=${1:-../../../../web/node_modules/@fontsource-variable/bricolage-grotesque/files}

# subset <file of the package> <characters>: these in the one weight and width.
# The name table stays whole: it carries the copyright.
subset() {
    fonttools varLib.instancer "$fonts/bricolage-grotesque-$1-standard-normal.woff2" \
        opsz=96 wdth=80 wght=800 --output "$tmp/static.ttf"
    pyftsubset "$tmp/static.ttf" --text="$2" \
        --layout-features='kern' --no-hinting --name-IDs='*' \
        --output-file="$tmp/$1.ttf"
}

# Capitals and digits for every cover; for artists' names also the other
# capitals of European languages in Latin script, the space and common
# punctuation. The package keeps the letters of Central and Eastern Europe
# in a file of their own, so pairs across the two files have no kerning.
subset latin "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞŒ !\"#\$%&'’()*+,-./:;?@–—"
subset latin-ext "ĀĂĄĆĊČĎĐĒĖĘĚĞĠĢĦĨĪĮİĲĶĹĻĽŁŃŅŇŊŌŐŔŖŘŚŞŠŤŨŪŬŮŰŲŴŶŸŹŻŽȘȚẀẂẄẞỲ"
pyftmerge --output-file=covers.ttf "$tmp/latin.ttf" "$tmp/latin-ext.ttf"

# The font is compiled into the binary, and its licence has to go with every
# copy: put the whole text into the field made for it.
python3 - <<'PY'
from fontTools.ttLib import TTFont

font = TTFont("covers.ttf", recalcTimestamp=False)
with open("OFL.txt", encoding="utf-8") as licence:
    font["name"].setName(licence.read(), 13, 3, 1, 0x409)
font.save("covers.ttf")
PY
