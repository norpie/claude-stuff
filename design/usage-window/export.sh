#!/bin/sh
# Writes data.js (the usage window's data from this machine's daemon) beside this script, for
# index.html. Run from anywhere in the repo.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../.."
json=$(nix develop -c cargo run -q -p claude-usage --example view_export -- "$@")
printf 'window.VIEW = %s;\n' "$json" > "$here/data.js"
echo "wrote $here/data.js"
