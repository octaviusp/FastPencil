#!/bin/zsh
# Builds FastPencil.app with the CLI inside it, in dist/ or the folder given. Signed for this Mac only.
set -euo pipefail
out=${${1:-${0:A:h}/../dist}:A}
cd "${0:A:h}/.."
target=${CARGO_TARGET_DIR:-target}
cargo build --release -p fastpencil -p fastpencil-app --target-dir "$target"
app=$out/FastPencil.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp assets/Info.plist "$app/Contents/"
cp "$target/release/fastpencil-app" "$target/release/fastpencil" "$app/Contents/MacOS/"
# The MIT license asks that its notice, OpenPencil's too, goes with every copy.
cp LICENSE "$app/Contents/Resources/"
[[ -f assets/FastPencil.icns ]] && cp assets/FastPencil.icns "$app/Contents/Resources/"
codesign --force --sign - "$app/Contents/MacOS/fastpencil"
codesign --force --sign - "$app"
du -sh "$app"
