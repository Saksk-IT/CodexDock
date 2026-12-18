param(
    [string]$Directory = (Join-Path $env:LOCALAPPDATA 'CodexDock\releases'),
    [string]$ShareDirectory,
    [switch]$RememberShare,
    [switch]$LocalOnly
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$releaseDir = [System.IO.Path]::GetFullPath($Directory)
$shareFile = Join-Path $env:LOCALAPPDATA 'CodexDockPublisher\share.txt'
if ($RememberShare -and [string]::IsNullOrWhiteSpace($ShareDirectory)) {
    throw 'Specify -ShareDirectory with -RememberShare.'
}
if ($LocalOnly -and ($ShareDirectory -or $PSBoundParameters.ContainsKey('Directory'))) {
    throw 'Use -LocalOnly without -ShareDirectory or -Directory.'
}
# An explicit -Directory keeps the original single-destination behaviour.
if (!$LocalOnly -and !$PSBoundParameters.ContainsKey('Directory') -and
    !$PSBoundParameters.ContainsKey('ShareDirectory') -and (Test-Path -LiteralPath $shareFile)) {
    $ShareDirectory = [System.IO.File]::ReadAllText($shareFile).Trim()
}
$destinations = @($releaseDir)
if ($ShareDirectory) {
    if ($ShareDirectory -notmatch '^(?:[A-Za-z]:[\\/]|\\\\[^\\?.][^\\]*\\[^\\]+)' -or
        $ShareDirectory -match '[\r\n]') {
        throw 'Use an absolute Windows or UNC path for -ShareDirectory.'
    }
    $ShareDirectory = [System.IO.Path]::GetFullPath($ShareDirectory)
    $destinations += $ShareDirectory
}
& "$PSScriptRoot\dev.ps1" build --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$version = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$binary = Get-Item -LiteralPath 'target\release\codexdock.exe'
if ($binary.VersionInfo.ProductName -ne 'CodexDock' -or $binary.VersionInfo.ProductVersion -ne $version) {
    throw 'Release binary does not match Cargo.toml'
}
& "$PSScriptRoot\dev.ps1" run --locked --example publish '--' publish @destinations
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if ($RememberShare) {
    [System.IO.File]::WriteAllText($shareFile, $ShareDirectory)
    Write-Host "Saved additional release folder: $ShareDirectory"
}
exit 0
