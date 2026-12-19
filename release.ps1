param([string]$Directory = (Join-Path $env:LOCALAPPDATA 'CodexDock\releases'))
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$releaseDir = [System.IO.Path]::GetFullPath($Directory)
& "$PSScriptRoot\dev.ps1" build --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$version = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$binary = Get-Item -LiteralPath 'target\release\codexdock.exe'
if ($binary.VersionInfo.ProductName -ne 'CodexDock' -or $binary.VersionInfo.ProductVersion -ne $version) {
    throw 'Release binary does not match Cargo.toml'
}
& "$PSScriptRoot\dev.ps1" run --locked --example publish '--' publish $releaseDir
exit $LASTEXITCODE
