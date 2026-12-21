#requires -Version 7.2
[CmdletBinding()]
param(
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [switch]$LocalOnly,
    [switch]$MacOnly,
    [switch]$WindowsOnly,
    [switch]$Retry,
    [string]$Package
)
. "$PSScriptRoot/scripts/release-common.ps1"
if ($MacOnly -and $WindowsOnly) { throw '-MacOnly 和 -WindowsOnly 不能同时使用' }
if ($Package) {
    if (!$Retry -or $Version) { throw '请用 -Retry -Package <签名包目录> 单独指定已签名版本' }
    $Package = (Resolve-Path -LiteralPath $Package).Path
}
Push-Location -LiteralPath $DockRoot
$lock = $null
try {
    $gitDir = Invoke-DockGit rev-parse --path-format=absolute --git-common-dir
    $lock = [IO.File]::Open((Join-Path $gitDir 'dock-release.lock'),'OpenOrCreate','ReadWrite','None')
    if ($MacOnly) {
        if (!$IsMacOS -or $env:LOCALAPPDATA) { throw '请在原生 macOS 环境运行 -MacOnly' }
        . "$PSScriptRoot/scripts/release-macos.ps1"
        if (!$Retry) {
            if ($Package) { throw '首次构建不能指定签名包目录' }
            $Package = New-DockMacPackage $Version
        } elseif (!$Package) {
            if (!$Version) { $Version = Get-DockVersion }
            $Package = Join-Path (Get-DockReleaseRoot) "versions/$Version"
        }
        $record = Read-DockReceipt $Package -MacOnly
        if ($Version -and $record.version -cne $Version) { throw '请求版本与存档不符' }
        Publish-DockLocalMac $Package $record
    } elseif ($Retry) {
        if (!$Package) {
            if (!$Version) { $Version = Get-DockVersion }
            $Package = Join-Path (Get-DockReleaseRoot) "versions/$Version"
        }
        $record = Read-DockReceipt $Package
        if ($WindowsOnly -and !$record.windowsOnly) { throw '发布记录与 -WindowsOnly 不符' }
        if ($Version -and $record.version -cne $Version) { throw '请求版本与存档不符' }
        if (!$record.local) { Publish-DockLocal $Package $record }
        Write-Host "复用已签名的 v$($record.version)  $($record.commit)"
    } else {
        if (!$IsWindows) { throw 'Windows 版需要在 Windows 构建和签名。可用 -Retry -Package 上传已有签名包' }
        Assert-DockClean
        Invoke-DockCargo run --locked --example publish '--' check-key
        # Keep main unchanged if preparing or testing a new version fails.
        $temporary = $null
        if ((Invoke-DockGit branch --show-current) -ceq 'main') {
            $temporary = 'codex/release-' + [guid]::NewGuid().ToString('N').Substring(0,8)
            Invoke-DockGit switch -c $temporary
        }
        $mainRoot = Merge-DockMain -Prepare {
            New-DockVersion $Version -WindowsOnly:$WindowsOnly
            if ((Test-DockWindowsOnly HEAD) -ne [bool]$WindowsOnly) { throw '请核对已准备版本的 -WindowsOnly 参数' }
        }
        if ($temporary) { Invoke-DockGit branch -d -- $temporary | Out-Host }
        Set-Location -LiteralPath $mainRoot
        . "$mainRoot/scripts/release-common.ps1"
        $Package = New-DockPackage
        $record = Get-Content -Raw -LiteralPath "$Package/release.json" | ConvertFrom-Json
    }
    # A slow remote must never hold the local version/merge lock.
    $lock.Dispose()
    $lock = $null
    if (!$LocalOnly -and $record.local) {
        $prompt = $env:GIT_TERMINAL_PROMPT
        $interactive = $env:GCM_INTERACTIVE
        try {
            $env:GIT_TERMINAL_PROMPT = '0'
            $env:GCM_INTERACTIVE = 'Never'
            . "$DockRoot/scripts/release-github.ps1"
            Publish-DockGitHub $Package $record
            & "$DockRoot/scripts/verify-release.ps1" -Package $Package -MacOnly:$MacOnly
        } catch {
            Write-Warning "本机发布已保留，GitHub 步骤未完成。$($_.Exception.Message)"
            $mode = if ($MacOnly) { ' -MacOnly' } else { '' }
            Write-Warning "排除问题后执行 .\release.ps1$mode -Retry -Package `"$Package`""
        } finally {
            $env:GIT_TERMINAL_PROMPT = $prompt
            $env:GCM_INTERACTIVE = $interactive
        }
    }
    $status = Get-Content -Raw -LiteralPath "$Package/release.json" | ConvertFrom-Json
    foreach ($item in ([ordered]@{local='本机发布';pushed='GitHub 同步';published='公开发布';verified='公开下载验签';upgraded='旧版升级验收'}).GetEnumerator()) {
        $label = if ($status.($item.Key)) { '完成' } else { '待完成' }
        Write-Host "$($item.Value)  $label"
    }
    $status | Select-Object version,commit,local,pushed,published,verified,upgraded
} finally {
    if ($lock) { $lock.Dispose() }
    Pop-Location
}
