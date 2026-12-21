#requires -Version 7.2
param([Parameter(Mandatory)][string]$Package,[switch]$MacOnly)
. "$PSScriptRoot/release-github.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
$record = Read-DockReceipt $Package -MacOnly:$MacOnly
$version = $record.version
$sha = $record.commit
$tag = "v$version"
if ((Get-DockTag $tag) -ne $sha) { throw '提交与公开标签不符' }
if ($MacOnly) {
    $expected = @(Get-DockMacOnlyAssets $Package $record)
} else {
    $expected = @(Get-DockAssets $Package $version)
    if ($record.windowsOnly -and $record.macIndex) { $expected += Get-DockPreviousMacIndex $record }
}
if ($record.dualPlatform) {
    if (!$record.macDigests) { throw '缺少 Mac 构建摘要' }
    $expected += @(Get-DockReleaseMacAssets $record)
}
$dir = Join-Path $DockRoot "target/verify-$tag-$([guid]::NewGuid())"
New-Item -Path $dir -ItemType Directory -Force | Out-Null
if ((Get-Item -LiteralPath $dir).LinkType) { throw '请使用独立的本机验收目录' }
$base = "https://github.com/$DockRepo/releases"
# The public redirect and all downloads must work without credentials.
$web = @{Headers=@{'Cache-Control'='no-cache';'User-Agent'='CodexDock-release-check'}
    DisableKeepAlive=$true;TimeoutSec=120;MaximumRedirection=5;ErrorAction='Stop'}
for ($try=1; ; $try++) {
    try {
        # The maintainer API checks the complete asset set. Independently confirm
        # the anonymous Latest redirect and both actual client download URLs.
        $published = Invoke-DockApi 'releases/latest'
        if ($published.tag_name -cne $tag -or $published.draft -or $published.prerelease) { throw '最新版尚未同步' }
        Assert-DockAssets $published $expected
        $page = Invoke-WebRequest @web -Uri "$base/latest" -Method Head
        if ($page.BaseResponse.RequestMessage.RequestUri.AbsoluteUri -cne "$base/tag/$tag") {
            throw '匿名访问 Latest 未指向目标版本'
        }
        foreach ($file in $expected) {
            $name = $file.Name
            $url = if ($name -cin 'latest.json','latest-macos-arm64.json') { "$base/latest/download/$name" } else { "$base/download/$tag/$name" }
            $dest = Join-Path $dir $name
            if ($IsMacOS) {
                & /usr/bin/curl -q --proto '=https' --proto-redir '=https' -fsSL --max-time 120 --speed-limit 1024 --speed-time 20 -H 'Cache-Control: no-cache' -o $dest $url
                if ($LASTEXITCODE) { throw "匿名下载失败 $name" }
            } else {
                Invoke-WebRequest @web -Uri $url -OutFile $dest
            }
            if ((Get-Item -LiteralPath $dest).Length -ne $file.Size -or
                "sha256:$((Get-FileHash -LiteralPath $dest).Hash)" -ne $file.Digest) {
                throw "公开附件与本机不符 $name"
            }
            Write-Host "$name  $($file.Size) bytes  $($file.Digest)"
        }
        break
    } catch {
        if ($try -ge 5) { throw }
        Write-Warning "匿名下载验收未通过，稍后重试（第 $try 次）"
        Start-Sleep -Seconds (5*$try)
    }
}
if (!$MacOnly) { Test-DockPackage $dir $version }
if ($record.macSigned) {
    Invoke-DockCargo run --locked --example publish '--' verify-mac $dir $version
    if ($record.macIndex) { Invoke-DockCargo run --locked --example publish '--' verify-mac-index $dir $version }
}
$record.verified = $true
Save-DockReceipt $record $Package
Write-Host "公开下载及验签通过  $base/tag/$tag"
if ($record.upgraded) { return }
if ($MacOnly) {
    $fromVersion = Get-DockMacUpgradeBase $record.previous
    & /bin/bash "$DockRoot/scripts/test-macos-upgrade.sh" $dir $fromVersion $version
    if ($LASTEXITCODE) { throw '从旧版 Mac 升级验收失败' }
    $record.upgraded = $true
    Save-DockReceipt $record $Package
    Write-Host "已验收 Mac v$fromVersion 升级至 v$version"
    return
}
if (!$IsWindows -or (Get-DockVersion) -ne $version) {
    Write-Warning "旧版升级待验收。在 Windows 检出 $tag 后用 -Retry -Package 指定原包"
    return
}
$fromVersion = $record.previous
$priorDir = Join-Path $dir 'previous'
New-Item -ItemType Directory -Path $priorDir | Out-Null
$priorUrl = "$base/download/v$fromVersion"
Invoke-WebRequest @web -Uri "$priorUrl/latest.json" -OutFile "$priorDir/latest.json"
$manifest = Get-Content -Raw -LiteralPath "$priorDir/latest.json" | ConvertFrom-Json
if ($manifest.version -cnotmatch '^\d+\.\d+\.\d+$' -or [version]$manifest.version -gt [version]$fromVersion) {
    throw '上一版 Windows 清单版本不符'
}
$fromVersion = $manifest.version
$priorUrl = "$base/download/v$fromVersion"
$prior = Join-Path (Get-DockReleaseRoot) "CodexDock-windows-x86_64-$fromVersion.exe"
$name = Split-Path $prior -Leaf
if ((Test-Path -LiteralPath $prior -PathType Leaf) -and (Get-FileHash -LiteralPath $prior).Hash -eq $manifest.sha256) {
    Copy-Item -LiteralPath $prior -Destination "$priorDir/$name"
} else {
    Invoke-WebRequest @web -Uri "$priorUrl/$name" -OutFile "$priorDir/$name"
}
Test-DockPackage $priorDir $fromVersion
$oldDir = $env:CODEXDOCK_TEST_FROM_DIR
$old = $env:CODEXDOCK_TEST_FROM_VERSION
try {
    $env:CODEXDOCK_TEST_FROM_DIR = $priorDir
    $env:CODEXDOCK_TEST_FROM_VERSION = $fromVersion
    $test = 'update::tests::github_release_upgrades_a_copy_and_keeps_the_original'
    $output = & "$DockRoot/dev.ps1" test --locked $test '--' --ignored --exact
    $output | Out-Host
    if ($LASTEXITCODE -or !($output -match 'test result: ok\. 1 passed')) { throw '真实升级验收未通过' }
} finally {
    $env:CODEXDOCK_TEST_FROM_DIR = $oldDir
    $env:CODEXDOCK_TEST_FROM_VERSION = $old
}
$record.upgraded = $true
Save-DockReceipt $record $Package
Write-Host "已验收 $sha  $base/tag/$tag"
