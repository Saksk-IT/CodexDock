#!/bin/bash
# CI and local builds are ad hoc signed. Distribution explicitly requires both
# a Developer ID identity and a notarytool profile on the maintainer's Mac.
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
archive="CodexDock-macos-arm64-$version.zip"
distribution=false
output=dist
test_swift=
test_rust=
case "${1-}" in
    '') ;;
    --recovery-test)
        output=dist/recovery-test
        test_swift="-D RECOVERY_TEST"
        test_rust="--features recovery-test"
        ;;
    --distribution)
        : "${MACOS_SIGN_IDENTITY:?Set a Developer ID Application identity}"
        : "${MACOS_NOTARY_PROFILE:?Set the notarytool keychain profile}"
        [[ "$MACOS_SIGN_IDENTITY" == "Developer ID Application: "* ]]
        distribution=true
        ;;
    *) echo 'Usage: bash scripts/build-macos.sh [--distribution | --recovery-test]' >&2; exit 1 ;;
esac
[[ $# -le 1 ]]
mkdir -p "$output" "$CARGO_TARGET_DIR"
stage=$(mktemp -d "$CARGO_TARGET_DIR/codexdock-mac.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
# The staging directory stays private. The app itself must work for any
# local user after installation, including when the builder uses umask 077.
umask 022
app="$stage/CodexDock.app"
contents="$app/Contents"
mkdir -p "$contents"/{MacOS,Helpers,Resources} "$stage/CodexDock.iconset"

export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build/home"$'\x1f'"--remap-path-prefix=$PWD=/build/source"
cargo build --locked --release --target "$target" -p codexdock-core --lib
cargo build --locked --release --target "$target" --bin codexdock $test_rust
install -m 755 "$CARGO_TARGET_DIR/$target/release/codexdock" "$contents/Helpers/codexdock"
xcrun swiftc $test_swift -parse-as-library -O -warnings-as-errors -target "arm64-apple-macosx$MACOSX_DEPLOYMENT_TARGET" \
    -I crates/core/include "$CARGO_TARGET_DIR/$target/release/libcodexdock_core.a" -Xlinker -dead_strip \
    -file-prefix-map "$PWD=/build/source" macos/*.swift -o "$contents/MacOS/CodexDock"

# ld emits OSO records with the absolute path of static Rust archive members.
# Strip debug records before signing. The package test still checks both executables.
xcrun strip -S "$contents/MacOS/CodexDock"

cp macos/Info.plist "$contents/"
if [[ -n "$test_swift" ]]; then
    plutil -replace CFBundleIdentifier -string io.github.saksk-it.CodexDock.recoverytest "$contents/Info.plist"
    plutil -replace CFBundleDisplayName -string 'CodexDock 切号测试版' "$contents/Info.plist"
fi
for key in CFBundleVersion CFBundleShortVersionString; do
    plutil -replace "$key" -string "$version" "$contents/Info.plist"
done
plutil -lint "$contents/Info.plist"
cp LICENSE NOTICE.md assets/update.pub "$contents/Resources/"
for size in 16 32 128 256 512; do
    icon="$stage/CodexDock.iconset/icon_${size}x${size}"
    sips -z "$size" "$size" assets/logo.png --out "$icon.png" >/dev/null
    sips -z "$((size*2))" "$((size*2))" assets/logo.png --out "$icon@2x.png" >/dev/null
done
iconutil -c icns "$stage/CodexDock.iconset" -o "$contents/Resources/CodexDock.icns"
sign=(--force --options runtime --sign - --timestamp=none)
if $distribution; then
    sign=(--force --options runtime --sign "$MACOS_SIGN_IDENTITY" --timestamp)
fi
codesign "${sign[@]}" "$contents/Helpers/codexdock"
codesign "${sign[@]}" --entitlements macos/CodexDock.entitlements "$app"
codesign --verify --strict --deep "$app"
# Only the UI may ask macOS to reopen the existing client window.
codesign -d --entitlements - --xml "$app" 2>/dev/null | python3 -c '
import plistlib, sys
assert plistlib.loads(sys.stdin.buffer.read())["com.apple.security.automation.apple-events"] is True'
if $distribution; then
    ditto -c -k --keepParent "$app" "$stage/submit.zip"
    bash scripts/test-macos.sh "$stage/submit.zip"
    xcrun notarytool submit "$stage/submit.zip" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
    spctl --assess --type execute --verbose "$app"
fi
if $distribution; then
    ditto -c -k --keepParent "$app" "$stage/$archive"
else
    ditto -c -k --keepParent --norsrc --noextattr --noacl "$app" "$stage/$archive"
fi
bash scripts/test-macos.sh "$stage/$archive"
# Both formats carry the same signed bundle. No installer scripts are needed.
disk="CodexDock-macos-arm64-$version.dmg"
mkdir "$stage/volume"
ditto "$app" "$stage/volume/CodexDock.app"
ln -s /Applications "$stage/volume/Applications"
# Use an explicit filesystem size and convert a completed volume. On macOS 15
# one-step compression with automatic sizing can produce an unreadable DMG.
hdiutil create -volname CodexDock -srcfolder "$stage/volume" -fs HFS+ -size 48m \
    -format UDRW "$stage/writable.dmg"
for format in UDZO UDRO; do
    candidate="$stage/$format.dmg"
    if hdiutil convert "$stage/writable.dmg" -format "$format" -o "$candidate" &&
        hdiutil verify "$candidate"; then
        mv "$candidate" "$stage/$disk"
        break
    fi
    echo "Disk image $format failed verification" >&2
done
[[ -s "$stage/$disk" ]]
if $distribution; then
    codesign --force --sign "$MACOS_SIGN_IDENTITY" --timestamp "$stage/$disk"
    codesign --verify --strict "$stage/$disk"
    xcrun notarytool submit "$stage/$disk" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
    xcrun stapler staple "$stage/$disk"
    xcrun stapler validate "$stage/$disk"
    spctl --assess --type open --context context:primary-signature --verbose "$stage/$disk"
    hdiutil verify "$stage/$disk"
fi
(
    # A failed detach must never make the volume part of staging cleanup.
    mountpoint=$(mktemp -d "${TMPDIR:-/tmp}/codexdock-volume.XXXXXXXX")
    trap 'hdiutil detach -quiet "$mountpoint" && rmdir "$mountpoint"' EXIT
    hdiutil attach -quiet -readonly -nobrowse -noautoopen -mountpoint "$mountpoint" "$stage/$disk"
    [[ "$(readlink "$mountpoint/Applications")" == /Applications ]]
    codesign --verify --strict --deep "$mountpoint/CodexDock.app"
    for binary in MacOS/CodexDock Helpers/codexdock; do
        cmp "$contents/$binary" "$mountpoint/CodexDock.app/Contents/$binary"
    done
    mkdir -p "$stage/mount-check"
    HOME="$stage/mount-check" "$mountpoint/CodexDock.app/Contents/MacOS/CodexDock" --smoke-test | grep -F 'CodexDock UI OK (0)'
    # Launch Services may briefly retain the mounted application after the smoke test exits.
    if ! hdiutil detach -quiet "$mountpoint"; then
        sleep 1
        hdiutil detach -quiet "$mountpoint"
    fi
    trap - EXIT
    if [[ -d "$mountpoint" ]]; then rmdir "$mountpoint"; fi
)
for product in "$archive" "$disk"; do
    (cd "$stage" && shasum -a 256 "$product" | tee "$product.sha256")
    mv -f "$stage/$product" "$stage/$product.sha256" "$output/"
done
(cd "$output" && shasum -a 256 -c "$archive.sha256" "$disk.sha256")
