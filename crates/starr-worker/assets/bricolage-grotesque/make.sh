#!/usr/bin/env bash
# Makes covers.ttf, the typeface of the mix covers, from the variable font the
# web app ships (@fontsource-variable/bricolage-grotesque 5.3.0): one weight
# and width, and only the characters covers use.
# Needs `just web-install` and `pip install fonttools==4.51.0 brotli`.
set -euo pipefail
cd "$(dirname "$0")"
export SOURCE_DATE_EPOCH=0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
font=${1:-../../../../web/node_modules/@fontsource-variable/bricolage-grotesque/files/bricolage-grotesque-latin-standard-normal.woff2}

fonttools varLib.instancer "$font" opsz=96 wdth=80 wght=800 --output "$tmp/static.ttf"
# The name table stays whole: it carries the copyright.
# Capitals and digits for every cover; for artists' names also the other
# capitals of Western European languages, the space and common punctuation.
pyftsubset "$tmp/static.ttf" \
    --text="ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞŒ !\"#\$%&'’()*+,-./:;?@–—" \
    --layout-features='kern' --no-hinting --name-IDs='*' \
    --output-file=covers.ttf

# The font is compiled into the binary, and its licence has to go with every
# copy: put the whole text into the field made for it.
python3 - <<'PY'
from fontTools.ttLib import TTFont

font = TTFont("covers.ttf", recalcTimestamp=False)
with open("OFL.txt", encoding="utf-8") as licence:
    font["name"].setName(licence.read(), 13, 3, 1, 0x409)
font.save("covers.ttf")
PY
