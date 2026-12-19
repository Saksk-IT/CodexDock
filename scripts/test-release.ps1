#requires -Version 7.2
. "$PSScriptRoot/release-common.ps1"

# Parse all entry points, including the production-only signing and verification paths.
foreach ($file in Get-ChildItem -Path "$PSScriptRoot/*.ps1","$DockRoot/release.ps1") {
    $errors = $null
    [Management.Automation.Language.Parser]::ParseFile($file.FullName,[ref]$null,[ref]$errors) | Out-Null
    if ($errors) { throw "$($file.Name) $($errors.Message)" }
}
$version = Get-DockVersion
if (!(Test-Path -LiteralPath "docs/releases/$version.md")) { throw "缺少 $version 发布说明" }

Assert-DockBuildPaths ([Text.Encoding]::ASCII.GetBytes('MZ /build/cargo/registry'))
foreach ($encoding in @([Text.Encoding]::UTF8,[Text.Encoding]::Unicode)) {
    $fixture = 'MZ ' + 'X:' + '\Users\Example\cargo\registry'
    try {
        Assert-DockBuildPaths ($encoding.GetBytes($fixture))
        throw 'Did not reject an embedded home directory'
    } catch {
        if ($_.Exception.Message -notlike '*个人目录*') { throw }
    }
}

# In-memory GitHub transport. Never sign, push or call GitHub in this test.
$expected = @(
    [pscustomobject]@{Name='package.exe';Path='package.exe';Digest='sha256:aaa';Size=4}
    [pscustomobject]@{Name='latest.json';Path='latest.json';Digest='sha256:bbb';Size=3}
)
$draft = [pscustomobject]@{id=42;draft=$true;tag_name='v1.0.0';assets=@()}
$uploads = [Collections.Generic.List[string]]::new()
function Invoke-DockApi([string]$Path,[string]$Method='GET',[string]$File) {
    if ($Path -eq 'releases/42' -and $Method -eq 'GET') { return $draft }
    if ($Path -ne 'releases/42/assets' -or $Method -ne 'POST') { throw "Unexpected API $Path" }
    $uploads.Add($File)
    if ($uploads.Count -eq 2) { throw 'interrupted before upload' }
    $item = $expected | Where-Object Path -eq $File
    $draft.assets += [pscustomobject]@{name=$item.Name;state='uploaded';digest=$item.Digest;size=$item.Size}
    if ($uploads.Count -eq 1) { throw 'interrupted after upload' }
}
function Assert-DockStopped([string]$Reason) {
    try { Send-DockAssets $draft $expected | Out-Null } catch {
        if ($_.Exception.Message -like "*$Reason*") { return }
        throw
    }
    throw "Expected error $Reason"
}
Assert-DockStopped 'interrupted before upload'
if ($draft.assets.Count -ne 1) { throw 'missing first asset' }
Send-DockAssets $draft $expected | Out-Null
Send-DockAssets $draft $expected | Out-Null
if (($uploads -join ',') -ne 'package.exe,latest.json,latest.json') { throw 'duplicated asset' }
$draft.assets[0].digest='sha256:bad'
Assert-DockStopped '附件异常'
$draft.assets[0].digest=$expected[0].Digest
$draft.assets[0].size=1
Assert-DockStopped '附件异常'
$draft.assets[0].size=4
$draft.assets[0].state='starter'
Assert-DockStopped '附件异常'
$draft.assets=@()
$draft.draft=$false
Assert-DockStopped '草稿状态已改变'
Write-Host 'PASS release retry, digest, size, incomplete uploads and immutable published files'
