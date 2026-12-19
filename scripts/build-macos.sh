#!/bin/bash
# Build a local Apple Silicon preview. This never reads distribution keys or publishes.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || {
    echo 'Use a native Apple Silicon shell with Xcode command line tools' >&2
    exit 1
}

target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
archive="CodexDock-macos-arm64-$version-preview.zip"
mkdir -p dist "$CARGO_TARGET_DIR"
stage=$(mktemp -d "$CARGO_TARGET_DIR/codexdock-mac.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
app="$stage/CodexDock.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Helpers,Resources} "$stage/CodexDock.iconset"

export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build/home"$'\x1f'"--remap-path-prefix=$PWD=/build/source"
cargo build --locked --release --target "$target" --bin codexdock
install -m 755 "$CARGO_TARGET_DIR/$target/release/codexdock" "$contents/Helpers/codexdock"
xcrun swiftc -parse-as-library -O -warnings-as-errors -target "arm64-apple-macosx$MACOSX_DEPLOYMENT_TARGET" \
    -file-prefix-map "$PWD=/build/source" macos/*.swift -o "$contents/MacOS/CodexDock"

cp macos/Info.plist "$contents/"
for key in CFBundleVersion CFBundleShortVersionString; do
    plutil -replace "$key" -string "$version" "$contents/Info.plist"
done
plutil -lint "$contents/Info.plist"
cp LICENSE NOTICE.md "$contents/Resources/"
for size in 16 32 128 256 512; do
    icon="$stage/CodexDock.iconset/icon_${size}x${size}"
    sips -z "$size" "$size" assets/logo.png --out "$icon.png" >/dev/null
    sips -z "$((size*2))" "$((size*2))" assets/logo.png --out "$icon@2x.png" >/dev/null
done
iconutil -c icns "$stage/CodexDock.iconset" -o "$contents/Resources/CodexDock.icns"
codesign --force --sign - --timestamp=none "$contents/Helpers/codexdock"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --deep "$app"
ditto -c -k --keepParent "$app" "$stage/$archive"
bash scripts/test-macos.sh "$stage/$archive"
mv -f "$stage/$archive" "dist/$archive"
(cd dist && shasum -a 256 "$archive" | tee "$archive.sha256")
