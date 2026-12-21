#!/bin/bash
# The native test host runs the packaged helper with a disposable, empty HOME.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]]
version=$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
archive="dist/CodexDock-macos-arm64-$version.zip"
(cd dist && shasum -a 256 -c "CodexDock-macos-arm64-$version.zip.sha256")
mkdir -p target/layout
host=$(mktemp -d "$PWD/target/layout-host.XXXXXXXX")
trap 'rm -rf -- "$host"' EXIT
app="$host/CodexDock.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$host/test-home"
/usr/bin/unzip -q "$archive" CodexDock.app/Contents/Info.plist CodexDock.app/Contents/Resources/CodexDock.icns CodexDock.app/Contents/Helpers/codexdock -d "$host"
[[ "$(plutil -extract CFBundleShortVersionString raw -o - "$contents/Info.plist")" == "$version" ]]
[[ -s "$contents/Resources/CodexDock.icns" ]]
plutil -replace CFBundleIdentifier -string io.github.saksk-it.CodexDock.layout "$contents/Info.plist"
cargo build --locked -p codexdock-core --lib --target aarch64-apple-darwin
xcrun swiftc -parse-as-library -D LAYOUT_TEST -warnings-as-errors -target arm64-apple-macosx14.0 \
    -I crates/core/include "${CARGO_TARGET_DIR:-$PWD/target}/aarch64-apple-darwin/debug/libcodexdock_core.a" -Xlinker -dead_strip \
    macos/*.swift tests/fixtures/macos-layout.swift -o "$contents/MacOS/CodexDock"
codesign --force --sign - --timestamp=none "$app"
client="$host/WindowTest.app"
mkdir -p "$client/Contents/MacOS"
plist="$client/Contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string "io.github.saksk-it.CodexDock.windowtest.$(uuidgen)" "$plist"
plutil -insert CFBundleExecutable -string WindowTest "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
xcrun swiftc -warnings-as-errors -target arm64-apple-macosx14.0 tests/fixtures/macos-window.swift -o "$client/Contents/MacOS/WindowTest"
codesign --force --sign - --timestamp=none "$client"
cp tests/fixtures/macos-recovery.py "$host/"
if [[ $# == 0 || "${1:-}" == --test-background ]]; then
    for menu in YES NO; do
        "$contents/MacOS/CodexDock" -showMenuBar "$menu" -poolSeconds 30 -liveSeconds 0 \
            --test-background YES | tee "$host/background.log"
        grep -q '^PASS background' "$host/background.log"
    done
    if [[ $# != 0 ]]; then exit 0; fi
fi
CODEXDOCK_TEST_PACKAGE="$PWD/$archive" "$contents/MacOS/CodexDock" "$@"
