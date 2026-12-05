#!/bin/sh
# Writes the logo's SVGs and renders icon.png and the Android launcher icons from them.
# Needs python3 and rsvg-convert (librsvg).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
res="$here/../gen/android/app/src/main/res"

python3 -I "$here/logo.py"
rsvg-convert -w 512 -h 512 "$here/logo.svg" -o "$here/icon.png"

for pair in mdpi:48 hdpi:72 xhdpi:96 xxhdpi:144 xxxhdpi:192; do
  density=${pair%%:*}
  size=${pair#*:}
  fg=$((size * 9 / 4))
  rsvg-convert -w "$size" -h "$size" "$here/logo.svg" -o "$res/mipmap-$density/ic_launcher.png"
  rsvg-convert -w "$size" -h "$size" "$here/logo-round.svg" -o "$res/mipmap-$density/ic_launcher_round.png"
  rsvg-convert -w "$fg" -h "$fg" "$here/logo-mark.svg" -o "$res/mipmap-$density/ic_launcher_foreground.png"
done
