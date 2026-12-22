#!/bin/bash
# The native test host runs the packaged helper with a disposable, empty HOME.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]]
version=$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
output=dist
test_swift=
if [[ "${1:-}" == --test-switch ]]; then
    output=dist/recovery-test
    test_swift="-D RECOVERY_TEST"
    shift
fi
archive="$output/CodexDock-macos-arm64-$version.zip"
(cd "$output" && shasum -a 256 -c "CodexDock-macos-arm64-$version.zip.sha256")
mkdir -p target/layout
host=$(mktemp -d "$PWD/target/layout-host.XXXXXXXX")
trap 'rm -rf -- "$host"' EXIT
app="$host/CodexDock.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$host/test-home"
/usr/bin/unzip -q "$archive" CodexDock.app/Contents/Info.plist CodexDock.app/Contents/Resources/{CodexDock.icns,logo.png,MenuMark.png,landscapes.png} CodexDock.app/Contents/Helpers/codexdock -d "$host"
[[ "$(plutil -extract CFBundleShortVersionString raw -o - "$contents/Info.plist")" == "$version" ]]
[[ -s "$contents/Resources/CodexDock.icns" ]]
plutil -replace CFBundleIdentifier -string io.github.saksk-it.CodexDock.layout "$contents/Info.plist"
cargo build --locked -p codexdock-core --lib --target aarch64-apple-darwin
xcrun swiftc $test_swift -parse-as-library -D LAYOUT_TEST -warnings-as-errors -target arm64-apple-macosx14.0 \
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
if [[ "${1:-}" == --test-continuity || "${1:-}" == --test-active ]]; then
    # One compiled host, fresh private store/desktop and markers per case.
    recovery_case() {
        local name=$1
        shift
        CODEXDOCK_TEST_PACKAGE="$PWD/$archive" "$contents/MacOS/CodexDock" --test-recovery "$@"
        mv "$host/test-home" "$host/finished-$name"
        mkdir "$host/test-home"
    }
    if [[ "$1" == --test-active ]]; then
        recovery_case active --active
        recovery_case resumed --active --native-resumed
        recovery_case deferred --active --wait-idle
        recovery_case cancelled --active --cancel-switch
        recovery_case changed --active --finished-before-quit
        recovery_case reconnected --active --restart
        recovery_case policy --active --policy-change
        if [[ -n "$test_swift" ]]; then
            recovery_case forced --active --force-switch
            recovery_case legacy --active --force-switch --restart --legacy-inspection
        fi
        exit 0
    fi
    recovery_case test-priority --stale-test --single
    recovery_case test-close --stale-test --before-close --manual
    recovery_case test-advanced --stale-test --before-close --manual --single --progressed
    recovery_case multi
    recovery_case single --single
    recovery_case manual --manual
    recovery_case advanced --manual --single --progressed
    recovery_case claimed --manual --claimed
    recovery_case uncertain --manual --single --lose-receipt
    recovery_case restart --restart
    recovery_case disabled --disabled
    exit 0
fi
CODEXDOCK_TEST_PACKAGE="$PWD/$archive" "$contents/MacOS/CodexDock" "$@"
