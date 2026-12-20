param([Parameter(ValueFromRemainingArguments=$true)][string[]] $CargoArgs)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$tools = Join-Path $PSScriptRoot '.tools'
if ($IsWindows -and !(Test-Path -LiteralPath $tools) -and (Test-Path -LiteralPath .git -PathType Leaf)) {
  $common = git rev-parse --path-format=absolute --git-common-dir
  if (!$LASTEXITCODE) { $tools = Join-Path (Split-Path $common -Parent) '.tools' }
}
$toolchain = Join-Path $tools 'rustup/toolchains/stable-x86_64-pc-windows-gnu/bin'
if (Test-Path -LiteralPath "$toolchain\cargo.exe") {
  # A copied checkout may not contain rustup's hard-linked proxies.
  $env:CARGO_HOME = "$tools\cargo"
  $env:RUSTUP_HOME = "$tools\rustup"
  $env:PATH = "$toolchain;$tools\mingw64\bin;$env:PATH"
}
if (!$CargoArgs) { $CargoArgs = @('run') }
& cargo @CargoArgs
exit $LASTEXITCODE
