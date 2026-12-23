#!/bin/bash
# Builds dist/YaUMM.app and dist/YaUMM-<version>.dmg for Apple silicon and Intel.
#
# By default the app only gets an ad-hoc signature. macOS then treats every new
# build as a different program and asks again for its permissions. A certificate
# avoids that: YAUMM_SIGN_IDENTITY="Apple Development" packaging/bundle.sh
set -euo pipefail
cd "$(dirname "$0")/.."

targets=(aarch64-apple-darwin x86_64-apple-darwin)
export MACOSX_DEPLOYMENT_TARGET=14.0
# Keeps the folders of the developer out of the published program. The unit
# separator allows spaces in paths.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"$'\x1f'"--remap-path-prefix=$PWD=yaumm"
export CFLAGS="-ffile-prefix-map=$HOME=~"
version=$(cargo metadata --no-deps --format-version 1 | plutil -extract packages.0.version raw -o - -)
app=dist/YaUMM.app
image=dist/YaUMM-$version.dmg
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

rustup target add "${targets[@]}"
binaries=()
for target in "${targets[@]}"; do
    cargo build --release --package yaumm --target "$target"
    binaries+=("target/$target/release/yaumm")
done

mkdir "$work/YaUMM.iconset"
swift packaging/icon.swift "$work/YaUMM.iconset"

rm -rf dist/YaUMM.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/yaumm"
iconutil --convert icns --output "$app/Contents/Resources/YaUMM.icns" "$work/YaUMM.iconset"
sed "s/@VERSION@/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
python3 packaging/licenses.py "$app/Contents/Resources/Licenses.txt" "${targets[@]}"
for language in packaging/*.lproj; do
    ditto "$language" "$app/Contents/Resources/$(basename "$language")"
done
codesign --force --options runtime --sign "${YAUMM_SIGN_IDENTITY:--}" "$app"
codesign --verify --strict "$app"

mkdir "$work/image"
ditto "$app" "$work/image/YaUMM.app"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -ov -volname YaUMM -srcfolder "$work/image" -format UDZO "$image"
echo "$image"
shasum -a 256 "$image"
