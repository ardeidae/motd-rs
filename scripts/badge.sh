#!/bin/sh
# Writes a flat "label | value" badge as SVG on stdout, for the README.
# Made here rather than by a badge service, so the repository depends on no
# third party: CI publishes the result on the "badges" branch.
#
# usage: badge.sh <label> <value> <green|yellow|red|grey>
set -eu

[ $# -eq 3 ] || { echo "usage: $0 <label> <value> <green|yellow|red|grey>" >&2; exit 1; }
label=$1 value=$2
case $3 in
  green) colour='#2ea043' ;;
  yellow) colour='#bf8700' ;;
  red) colour='#cf222e' ;;
  grey) colour='#6e7781' ;;
  *) echo "$0: unknown colour: $3" >&2; exit 1 ;;
esac
case $label$value in
  *[\&\<\>\"]*) echo "$0: label and value must not need XML escaping" >&2; exit 1 ;;
esac

# Verdana 11px averages about 7px per character; textLength makes the text
# fit that width exactly whatever font the viewer falls back to.
lw=$(( ${#label} * 7 )) vw=$(( ${#value} * 7 ))
lbox=$(( lw + 12 )) vbox=$(( vw + 12 ))
total=$(( lbox + vbox ))
lx=$(( lbox / 2 )) vx=$(( lbox + vbox / 2 ))

cat <<EOF
<svg xmlns="http://www.w3.org/2000/svg" width="$total" height="20" role="img" aria-label="$label: $value">
<title>$label: $value</title>
<clipPath id="r"><rect width="$total" height="20" rx="3"/></clipPath>
<g clip-path="url(#r)">
<rect width="$lbox" height="20" fill="#555"/>
<rect x="$lbox" width="$vbox" height="20" fill="$colour"/>
</g>
<g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11">
<text x="$lx" y="14" textLength="$lw" lengthAdjust="spacingAndGlyphs">$label</text>
<text x="$vx" y="14" textLength="$vw" lengthAdjust="spacingAndGlyphs">$value</text>
</g>
</svg>
EOF
