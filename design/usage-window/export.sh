#!/bin/sh
# Writes data.js (the usage window's data from this machine's daemon) beside this script, for
# index.html. Run from anywhere in the repo. Arguments go to view_export: `[state dir] [windows]
# [--refit]`; --refit refits the forecasts and the elsewhere series from the store, which it opens
# read-write, so give it a copy of the state dir.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../.."
json=$(nix develop -c cargo run -q -p claude-usage --example view_export -- "$@")
printf 'window.VIEW = %s;\n' "$json" > "$here/data.js"
echo "wrote $here/data.js"
