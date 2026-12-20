#!/bin/bash
# Install the public update on an isolated copy with the previous updater.
set -euo pipefail
cd "$(dirname "$0")/.."
package=$1
from=$2
to=$3
[[ "$package" = /* && "$from" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$to" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
stage=$(mktemp -d "$PWD/target/upgrade.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
prior="CodexDock-macos-arm64-$from.zip"
for file in "$prior" "$prior.sha256" "$prior.sig"; do
    curl --proto '=https' --proto-redir '=https' -fsSL --retry 2 --max-time 120 \
        "https://github.com/Saksk-IT/CodexDock/releases/download/v$from/$file" -o "$stage/$file"
done
cargo run --locked --example publish -- verify-mac "$stage" "$from"
cargo run --locked --example publish -- verify-mac "$package" "$to"
(cd "$stage" && shasum -a 256 -c "$prior.sha256")
ditto -x -k "$stage/$prior" "$stage"
git show "v$from:macos/MacUpdate.swift" > "$stage/MacUpdate.swift"
git show "v$from:macos/Updates.swift" | sed -n '/^struct Release: Decodable {/,/^}/p' >> "$stage/MacUpdate.swift"
xcrun swiftc -parse-as-library -warnings-as-errors -target arm64-apple-macosx14.0 \
    "$stage/MacUpdate.swift" tests/fixtures/macos-upgrade.swift -o "$stage/upgrade"
"$stage/upgrade" "$stage" "$package" "$from" "$to"
mkdir "$stage/home"
HOME="$stage/home" "$stage/CodexDock.app/Contents/MacOS/CodexDock" --smoke-test | grep -F 'CodexDock UI OK (0)'
