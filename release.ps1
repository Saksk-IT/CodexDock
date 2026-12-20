#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$FromVersion,
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [int]$Issue=0
)
. "$PSScriptRoot/scripts/cloud-release.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Assert-DockClean
if ((Invoke-DockGit branch --show-current) -ne 'main') { throw '只能在 main 发布' }
Invoke-DockGit fetch origin --prune --tags
$sha = Invoke-DockGit rev-parse HEAD
if ($sha -ne (Invoke-DockGit rev-parse origin/main)) { throw 'main 与远端不一致' }
$projectVersion = Get-DockVersion
if ($Version -and $Version -cne $projectVersion) { throw '指定版本与项目不一致' }
$mode = Get-DockCloudMode
if ($mode -ceq 'enabled') {
    if (!$Version) { throw '请传入明确获准的 -Version 和 -FromVersion' }
    & "$PSScriptRoot/scripts/task-release.ps1" -Mode Publish -Version $Version -FromVersion $FromVersion -Issue $Issue
    return
}
if ($mode -cne 'legacy') { throw '正在迁移签名密钥，已暂停正式发布' }
if (!$IsWindows) { throw '云签名尚未启用，请在原签名机上发布' }
$version = $projectVersion
$tag = "v$version"
$local = Join-Path $env:LOCALAPPDATA 'CodexDock/releases'
if ([version]$version -le [version]$FromVersion -or
    !(Test-Path -LiteralPath "$local/CodexDock-windows-x86_64-$FromVersion.exe" -PathType Leaf)) {
    throw '请指定本机已有的上一正式版用于升级验收'
}
$notes = Get-Content -Raw -LiteralPath "docs/releases/$version.md"
if (!$notes.Trim()) { throw '请先提交本版更新说明' }
$latest = Invoke-DockApi 'releases/latest'
$release = Get-DockRelease $tag
$target = Get-DockTag $tag
if ($target -and $target -ne $sha) { throw "远端 $tag 已指向其他提交" }
if ($latest.tag_name -notin @("v$FromVersion",$tag)) { throw "最新正式版已变化 $($latest.tag_name)" }
if ($release -and !$release.draft) {
    if ($target -ne $sha) { throw '已发布标签与源代码不一致' }
    & "$PSScriptRoot/scripts/verify-release.ps1" -FromVersion $FromVersion
    return
}
if ($release -and ($release.target_commitish -ne $sha -or $release.prerelease)) {
    throw '同版本草稿的目标提交或发布类型不符'
}
if (!(Test-Path -LiteralPath "$env:LOCALAPPDATA/CodexDockPublisher/signing-key.dpapi" -PathType Leaf)) {
    throw '请在持有原签名密钥的 Windows 用户下发版'
}
$prior = Get-DockAssets $local $FromVersion | Where-Object Name -like '*.exe'
$previous = $latest.assets | Where-Object name -ceq $prior.Name
if (!$previous -or $previous.digest -ne $prior.Digest -or $previous.size -ne $prior.Size) {
    throw '用于升级验收的历史 EXE 与 GitHub 不符'
}
Invoke-DockCargo test --locked
Invoke-DockCargo test --locked --example publish
Wait-DockChecks $sha main
Assert-DockClean
if ((Get-DockRemoteHead main) -ne $sha) { throw 'main 已变化，请先同步并复测' }

# A retry reuses the exact same signed build. Never replace a released version.
$binary = 'target/release/codexdock.exe'
$receipt = "target/release/dock-$version.json"
if (Test-Path -LiteralPath $receipt) {
    $saved = Get-Content -Raw -LiteralPath $receipt | ConvertFrom-Json
    if ($saved.commit -ne $sha -or $saved.hash -ne (Get-FileHash -LiteralPath $binary).Hash) {
        throw '上次构建记录与当前提交或产物不一致，请保留原件并核对'
    }
} else {
    Invoke-DockReleaseBuild
    $info = (Get-Item -LiteralPath $binary).VersionInfo
    if ($info.ProductName -ne 'CodexDock' -or $info.ProductVersion -ne $version) {
        throw '构建产物与 Cargo.toml 不一致'
    }
    Assert-DockBuildPaths ([IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $binary).Path))
    @{commit=$sha;hash=(Get-FileHash -LiteralPath $binary).Hash} |
        ConvertTo-Json | Set-Content -LiteralPath $receipt -Encoding utf8
}
Assert-DockClean
if ((Invoke-DockGit rev-parse HEAD) -ne $sha) { throw '构建期间提交已变化' }
$current = Get-Content -Raw -LiteralPath "$local/latest.json" | ConvertFrom-Json
if ($current.version -ne $version) { Invoke-DockCargo run --locked --example publish '--' publish }
Test-DockPackage $local
$expected = @(Get-DockAssets $local $version)
if (!$release) {
    try {
        $release = Invoke-DockApi releases POST @{
            tag_name=$tag;target_commitish=$sha;draft=$true;prerelease=$false
            name="CodexDock $tag";body=$notes
        }
    } catch {
        $release = Get-DockRelease $tag
        if (!$release -or !$release.draft -or $release.target_commitish -ne $sha) { throw }
    }
}
$release = Send-DockAssets $release $expected
if (!$release.draft -or $release.target_commitish -ne $sha -or
    (Get-DockRemoteHead main) -ne $sha -or (Invoke-DockApi 'releases/latest').tag_name -ne "v$FromVersion") {
    throw '草稿或主分支已发生变化，请先核对'
}
if (!$target) { Invoke-DockGit push origin "${sha}:refs/tags/$tag" }
if ((Get-DockTag $tag) -ne $sha) { throw '标签校验失败' }
Invoke-DockGit fetch origin tag $tag
try {
    Invoke-DockApi "releases/$($release.id)" PATCH @{draft=$false;prerelease=$false;make_latest='true'} | Out-Null
} catch {
    $published = Invoke-DockApi "releases/$($release.id)"
    if ($published.draft) { throw }
}
& "$PSScriptRoot/scripts/verify-release.ps1" -FromVersion $FromVersion
