#requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$FromVersion)
. "$PSScriptRoot/release-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Assert-DockClean
$version = Get-DockVersion
$tag = "v$version"
$sha = Invoke-DockGit rev-parse HEAD
if ((Get-DockTag $tag) -ne $sha) { throw '当前提交与远端版本标签不符' }
if ([version]$FromVersion -ge [version]$version) { throw '需要从更早版本验证升级' }
$local = Join-Path $env:LOCALAPPDATA 'CodexDock/releases'
$expected = @(Get-DockAssets $local $version)
Test-DockPackage $local
$dir = Join-Path $DockRoot "target/verify-$tag"
New-Item -Path $dir -ItemType Directory -Force | Out-Null
if ((Get-Item -LiteralPath $dir).LinkType) { throw '请使用独立的本机验收目录' }
$base = "https://github.com/$DockRepo/releases"
# These requests must succeed without the maintainer's credentials.
$web = @{Headers=@{'Cache-Control'='no-cache';'User-Agent'='CodexDock-release-check'}
    DisableKeepAlive=$true;TimeoutSec=120;MaximumRedirection=5;ErrorAction='Stop'}
for ($try=1; ; $try++) {
    try {
        $public = Invoke-RestMethod @web -Uri "https://api.github.com/repos/$DockRepo/releases/latest"
        if ($public.tag_name -cne $tag -or $public.draft -or $public.prerelease) { throw '公开最新版尚未同步' }
        Assert-DockAssets $public $expected
        foreach ($file in $expected) {
            $name = $file.Name
            $url = if ($name -eq 'latest.json') { "$base/latest/download/$name" } else { "$base/download/$tag/$name" }
            $dest = Join-Path $dir $name
            Invoke-WebRequest @web -Uri $url -OutFile $dest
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
Test-DockPackage $dir
$old = $env:CODEXDOCK_TEST_FROM_VERSION
try {
    $env:CODEXDOCK_TEST_FROM_VERSION = $FromVersion
    $test = 'update::tests::github_release_upgrades_a_copy_and_keeps_the_original'
    $output = & "$DockRoot/dev.ps1" test --locked $test '--' --ignored --exact
    $output | Out-Host
    if ($LASTEXITCODE -or !($output -match 'test result: ok\. 1 passed')) { throw '真实升级验收未通过' }
} finally {
    $env:CODEXDOCK_TEST_FROM_VERSION = $old
}
Write-Host "已验收 $sha  $base/tag/$tag"
