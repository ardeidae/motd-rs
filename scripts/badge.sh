#!/bin/sh
# Writes a flat "label | value" badge as SVG on stdout, for the README.
# Made here rather than by a badge service, so the repository depends on no
# third party: CI publishes the result on the "badges" branch.
#
# usage: badge.sh <label> <value> <green|yellow|red|grey>
set -eu

[ $# -eq 3 ] || { echo "usage: $0 <label> <value> <green|yellow|red|grey>" >&2; exit 1; }
label=$1 value=$2
# Top and bottom of a vertical gradient: the label and the green state use
# the colours of GitHub's own workflow badge, which sits next to these in the
# README; the other states use the matching shades of GitHub's palette.
case $3 in
  green) top='#34D058' bottom='#28A745' ;;
  yellow) top='#DBAB09' bottom='#B08800' ;;
  red) top='#D73A49' bottom='#CB2431' ;;
  grey) top='#959DA5' bottom='#6A737D' ;;
  *) echo "$0: unknown colour: $3" >&2; exit 1 ;;
esac
case $label$value in
  *[\&\<\>\"]*) echo "$0: label and value must not need XML escaping" >&2; exit 1 ;;
esac

# Text width in tenths of a pixel, from the advance widths of DejaVu Sans at
# 11px for printable ASCII (space to tilde): the font GitHub's own workflow
# badge asks for first, so the badges next to it get the same letter spacing.
# textLength then only nudges the text when the viewer falls back to another
# font, instead of stretching it to a flat per-character guess.
width() {
  printf '%s' "$1" | LC_ALL=C awk '
    BEGIN {
      split("35 44 51 92 70 105 86 30 43 43 55 92 35 40 35 37 " \
            "70 70 70 70 70 70 70 70 70 70 37 37 92 92 92 58 " \
            "110 75 75 77 85 70 63 85 83 32 32 72 61 95 82 87 " \
            "66 87 76 70 67 81 75 109 75 67 75 43 37 43 92 55 " \
            "55 67 70 60 70 68 39 70 70 31 31 64 31 107 70 67 " \
            "70 70 45 57 43 70 65 90 65 65 58 70 37 70 92", w, " ")
      for (i = 32; i < 127; i++) code[sprintf("%c", i)] = i
    }
    {
      for (i = 1; i <= length($0); i++) {
        c = substr($0, i, 1)
        if (!(c in code)) { print "non-ASCII character" > "/dev/stderr"; exit 1 }
        t += w[code[c] - 31]
      }
    }
    END { printf "%d\n", (t + 9) / 10 }'
}

lw=$(width "$label") vw=$(width "$value")
# 4px on each side of the text, like the state half of GitHub's badge.
lbox=$(( lw + 8 )) vbox=$(( vw + 8 ))
total=$(( lbox + vbox ))
lx=$(( lbox / 2 )) vx=$(( lbox + vbox / 2 ))

# Each text is drawn twice, the first time 1px lower in translucent black,
# for the same shadow as GitHub's badge.
cat <<EOF
<svg xmlns="http://www.w3.org/2000/svg" width="$total" height="20" role="img" aria-label="$label: $value">
<title>$label: $value</title>
<defs>
<linearGradient id="l" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#444D56"/><stop offset="1" stop-color="#24292E"/></linearGradient>
<linearGradient id="v" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="$top"/><stop offset="1" stop-color="$bottom"/></linearGradient>
<clipPath id="r"><rect width="$total" height="20" rx="3"/></clipPath>
</defs>
<g clip-path="url(#r)">
<rect width="$lbox" height="20" fill="url(#l)"/>
<rect x="$lbox" width="$vbox" height="20" fill="url(#v)"/>
</g>
<g text-anchor="middle" font-family="DejaVu Sans,Verdana,Geneva,sans-serif" font-size="11">
<g fill="#010101" fill-opacity=".3" aria-hidden="true">
<text x="$lx" y="15" textLength="$lw" lengthAdjust="spacingAndGlyphs">$label</text>
<text x="$vx" y="15" textLength="$vw" lengthAdjust="spacingAndGlyphs">$value</text>
</g>
<g fill="#fff">
<text x="$lx" y="14" textLength="$lw" lengthAdjust="spacingAndGlyphs">$label</text>
<text x="$vx" y="14" textLength="$vw" lengthAdjust="spacingAndGlyphs">$value</text>
</g>
</g>
</svg>
EOF
