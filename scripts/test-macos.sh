#!/bin/bash
# Inspect the extracted bundle and exercise it with disposable homes and a local fake CLI.
set -euo pipefail
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]]
[[ $# == 1 && -f "$1" ]]
sandbox=$(mktemp -d "${TMPDIR:-/tmp}/codexdock-test.XXXXXXXX")
trap 'rm -rf -- "$sandbox"' EXIT
sandbox=$(cd "$sandbox" && pwd -P)
builder_home=$HOME
export HOME="$sandbox/测试 用户"
project="$sandbox/项目 #1 & test"
mkdir -p "$HOME" "$project"
ditto -x -k "$1" "$sandbox/应用 目录"
app="$sandbox/应用 目录/CodexDock.app"
ui="$app/Contents/MacOS/CodexDock"
runtime="$app/Contents/Helpers/codexdock"
codesign --verify --strict --deep "$app"
plutil -lint "$app/Contents/Info.plist"
for exe in "$ui" "$runtime"; do
    file "$exe"
    [[ -x "$exe" && "$(lipo -archs "$exe")" == arm64 ]]
    if LC_ALL=C grep -aFq "$builder_home/" "$exe"; then
        echo "Build home path found in binary" >&2
        exit 1
    fi
done

export CODEXDOCK_CLI="$sandbox/模拟 CLI"
export CODEXDOCK_DESKTOP="$sandbox/absent.app"
export SKYDIVE_SETTINGS_TOKEN=fixture SKYDIVE_SETTINGS_SOCKET=fixture ELECTRON_RUN_AS_NODE=1
export CODEX_ELECTRON_USER_DATA_PATH=fixture CODEX_HOME=fixture OPENAI_API_KEY=fixture
cat > "$CODEXDOCK_CLI" <<'FIXTURE'
#!/bin/sh
set -eu
test "$CODEX_HOME" = "$EXPECTED_HOME"
test "$PWD" = "$EXPECTED_DIR"
test -z "${SKYDIVE_SETTINGS_TOKEN-}${SKYDIVE_SETTINGS_SOCKET-}${CODEX_ELECTRON_USER_DATA_PATH-}"
test -z "${OPENAI_API_KEY-}${ELECTRON_RUN_AS_NODE-}"
printf '%s\n' "${1:-cli}"
FIXTURE
chmod 700 "$CODEXDOCK_CLI"
"$ui" --smoke-test | grep -F 'CodexDock UI OK (0)'
a=$("$runtime" create "测试 A" "$project")
b=$("$runtime" create "测试 B")
[[ -n "$a" && -n "$b" && "$a" != "$b" ]]
base="$HOME/Library/Application Support/CodexDock"
export EXPECTED_HOME="$base/instances/$a" EXPECTED_DIR="$project"
[[ "$("$runtime" cli "$a")" == cli ]]
[[ "$("$runtime" resume "$a")" == resume ]]
export EXPECTED_HOME="$base/instances/$b" EXPECTED_DIR="$base/workspaces/$b"
[[ "$("$runtime" cli "$b")" == cli ]]
[[ -d "$base/instances/$a/desktop" && -d "$base/instances/$b/desktop" ]]
"$ui" --smoke-test | grep -F 'CodexDock UI OK (2)'
if "$runtime" desktop "$a" 2>"$sandbox/error"; then
    echo "Unexpected fallback from a missing explicit app" >&2
    exit 1
fi
grep -q CODEXDOCK_DESKTOP "$sandbox/error"
echo 'Apple Silicon bundle checks passed'
