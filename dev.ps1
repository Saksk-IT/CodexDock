param([Parameter(ValueFromRemainingArguments=$true)][string[]] $CargoArgs)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$toolchain = "$PSScriptRoot\.tools\rustup\toolchains\stable-x86_64-pc-windows-gnu\bin"
if (Test-Path -LiteralPath "$toolchain\cargo.exe") {
  # A copied checkout may not contain rustup's hard-linked proxies.
  $env:CARGO_HOME = "$PSScriptRoot\.tools\cargo"
  $env:RUSTUP_HOME = "$PSScriptRoot\.tools\rustup"
  $env:PATH = "$toolchain;$PSScriptRoot\.tools\mingw64\bin;$env:PATH"
}
if (!$CargoArgs) { $CargoArgs = @('run') }
& cargo @CargoArgs
exit $LASTEXITCODE
