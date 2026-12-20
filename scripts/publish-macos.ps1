#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [string]$Directory,
    [ValidatePattern('^[0-9a-f]{40}$')][string]$Commit,
    [switch]$StageOnly
)
. "$PSScriptRoot/release-github.ps1"
$ErrorActionPreference = 'Stop'
$tag = "v$Version"
if ($Directory) {
    if (!$Commit) { throw '手动提供目录时请指定对应的构建提交 -Commit' }
    $Directory = (Resolve-Path -LiteralPath $Directory).Path
}
Push-Location -LiteralPath $DockRoot
try {
    Assert-DockOrigin
    if (!$Commit) { $Commit = Invoke-DockGit rev-parse "refs/tags/$tag" }
    if ((Invoke-DockGit rev-parse "refs/tags/$tag") -ne $Commit -or (Get-DockTag $tag) -ne $Commit) {
        throw '版本标签与 Mac 构建提交不同'
    }
    $receipt = Join-Path (Get-DockReleaseRoot) "versions/$Version"
    $record = Read-DockReceipt $receipt
    if (!$record.local -or !$record.published -or $record.commit -ne $Commit) { throw '请先发布并核对对应版本' }
    if (!$Directory) { $Directory = Get-DockMacBuild $Version $Commit }
    $files = @(Get-DockMacAssets $Directory $Version)
    if ($StageOnly) {
        Write-Host "已按标签核对 $tag 的 Mac 安装包与校验文件，未上传。"
        return
    }
    $expected = @(Get-DockAssets $receipt $Version) + @($files)
    $release = Get-DockRelease $tag
    if (!$release -or $release.draft -or $release.prerelease -or $release.tag_name -cne $tag) {
        throw '尚无对应的公开正式版本'
    }
    Assert-DockAssets $release @(Get-DockAssets $receipt $Version)
    Assert-DockAssets $release $expected -Partial
    $api = "releases/$($release.id)"
    foreach ($file in $files) {
        if ($file.Name -cin $release.assets.name) { continue }
        if ($release.immutable) { throw '此版本已锁定，保留原附件' }
        try { Invoke-DockApi "$api/assets" POST -File $file.Path | Out-Null }
        catch {
            if ($file.Name -cnotin (Invoke-DockApi $api).assets.name) { throw }
        }
        Write-Host "已上传 $($file.Name)"
    }
    $release = Invoke-DockApi $api
    Assert-DockAssets $release $expected
    if ($release.tag_name -cne $tag -or $release.draft -or $release.prerelease) { throw '发布状态发生变化' }
    $dir = Join-Path $DockRoot "target/verify-mac-$tag-$([guid]::NewGuid().ToString('N'))"
    [IO.Directory]::CreateDirectory($dir) | Out-Null
    foreach ($file in $files) {
        $url = "https://github.com/$DockRepo/releases/download/$tag/$($file.Name)"
        $dest = Join-Path $dir $file.Name
        Invoke-WebRequest -Uri $url -OutFile $dest -TimeoutSec 90 -MaximumRedirection 5
        if ((Get-Item -LiteralPath $dest).Length -ne $file.Size -or
            "sha256:$((Get-FileHash -LiteralPath $dest).Hash)" -ne $file.Digest) { throw '公开文件不一致' }
        Write-Host "已匿名下载并复核 $($file.Name)"
    }
} finally { Pop-Location }
