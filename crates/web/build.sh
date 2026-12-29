#!/bin/sh
# Makes `dist/`, what the server gives a browser: the page, and `assets/` beside it.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
target=${CARGO_TARGET_DIR:-$here/../../target}
cd "$here/../.."
# Small before fast: what it works out in a frame takes microseconds either way.
cargo build --quiet -p fastpencil-web --lib --release --target wasm32-unknown-unknown --config 'profile.release.opt-level="s"'
rm -rf "$here/dist"
mkdir -p "$here/dist/assets"
wasm=$target/wasm32-unknown-unknown/release/fastpencil_web.wasm
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
    --enable-reference-types --enable-multivalue "$wasm" -o "$here/dist/assets/core.wasm"
else
  cp "$wasm" "$here/dist/assets/core.wasm"
fi
cp "$here/page/index.html" "$here/dist/"
cp "$here"/page/*.js "$here"/page/*.css "$here"/page/*.svg docs/inter.woff2 docs/favicon.svg "$here/dist/assets/"
