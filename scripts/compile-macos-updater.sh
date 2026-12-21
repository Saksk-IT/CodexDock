#!/bin/bash
# Rebuild the updater actually used by a previous release. Never link it
# against today's policy when checking that an older client can upgrade.
set -euo pipefail
cd "$(dirname "$0")/.."
ref=$(git rev-parse --verify --end-of-options "$1^{commit}")
stage=$2
[[ "$stage" = /* && -d "$stage" ]]
git show "$ref:macos/MacUpdate.swift" > "$stage/MacUpdate.swift"
git show "$ref:macos/Updates.swift" | sed -n '/^struct Release: [[:alpha:]]* {/,/^}/p' >> "$stage/MacUpdate.swift"

set -- -parse-as-library -warnings-as-errors -target arm64-apple-macosx14.0
if grep -q '^import CodexDockCore$' "$stage/MacUpdate.swift"; then
    export MACOSX_DEPLOYMENT_TARGET=14.0
    source_dir="$stage/updater-source"
    mkdir "$source_dir"
    git archive "$ref" Cargo.toml Cargo.lock crates/core src/main.rs | tar -xf - -C "$source_dir"
    cargo build --locked --manifest-path "$source_dir/Cargo.toml" -p codexdock-core --lib \
        --target aarch64-apple-darwin --target-dir "$stage/updater-build"
    set -- "$@" -I "$source_dir/crates/core/include" \
        "$stage/updater-build/aarch64-apple-darwin/debug/libcodexdock_core.a" -Xlinker -dead_strip
fi
xcrun swiftc "$@" "$stage/MacUpdate.swift" tests/fixtures/macos-upgrade.swift -o "$stage/upgrade"
