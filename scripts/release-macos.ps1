#requires -Version 7.2
. "$PSScriptRoot/macos-assets.ps1"

function New-DockMacPackage([string]$Requested) {
    Assert-DockClean
    if ((Invoke-DockGit branch --show-current) -ceq 'main') { throw '请在独立的任务工作区准备 Mac 版本' }
    $null = Merge-DockMain -Prepare {
        New-DockVersion $Requested -MacOnly
        $v = Get-DockVersion
        $sha = Invoke-DockGit rev-parse HEAD
        if (Test-DockWindowsOnly $sha) { throw '已准备的版本仅限 Windows 发布' }
        if ((Invoke-DockGit log -1 --format=%B $sha) -cnotcontains '[skip ci]') {
            throw '请在待发布的最后一次提交中单独写一行 [skip ci]，以免触发远程构建'
        }
        if (Test-Path -LiteralPath (Join-Path (Get-DockReleaseRoot) "versions/$v")) {
            throw "已有 v$v 的存档，请用 -MacOnly -Retry"
        }
        Assert-DockPublic (Get-Content -Raw -LiteralPath "docs/releases/$v.md")
        Invoke-DockCargo test --locked --target aarch64-apple-darwin
        foreach ($script in 'build-macos','test-macos-layout') {
            & /bin/bash "$DockRoot/scripts/$script.sh" | Out-Host
            if ($LASTEXITCODE) { throw "Mac 验证失败 $script" }
        }
        if ((Invoke-DockGit rev-parse HEAD) -ne $sha) { throw '本机构建期间提交已变化' }
    }
    $version = Get-DockVersion
    $sha = Invoke-DockGit rev-parse HEAD
    $bump = Invoke-DockGit log -1 --format=%H '-G^version = "' -- Cargo.toml
    $prior = (Invoke-DockGit show "$bump^:Cargo.toml" | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches.Groups[1].Value
    if (!$prior -or [version]$prior -ge [version]$version) { throw '无法确定 Mac 上一版' }
    $files = @(Get-DockMacAssets "$DockRoot/dist" $version -RequireKey)
    $record = [pscustomobject]@{version=$version;commit=$sha;previous=$prior;built=$true;local=$false
        pushed=$false;published=$false;verified=$false;upgraded=$false;macOnly=$true;macSigned=$false;macIndex=$true
        macDigests=($files.Digest -join ',');windowsDigest=$null}
    $root = Join-Path (Get-DockReleaseRoot) 'versions'
    [IO.Directory]::CreateDirectory($root) | Out-Null
    $stage = Join-Path $root ('.staging-' + [guid]::NewGuid())
    $directory = Join-Path $root $version
    & /bin/mkdir -m 700 $stage
    if ($LASTEXITCODE) { throw '无法创建本机 Mac 发布目录' }
    foreach ($file in $files) { [IO.File]::Copy($file.Path,(Join-Path $stage $file.Name)) }
    $copy = @(Get-DockMacAssets $stage $version -RequireKey)
    if (($copy.Digest -join ',') -cne $record.macDigests) { throw 'Mac 归档摘要不符' }
    Save-DockReceipt $record $stage
    [IO.Directory]::Move($stage,$directory)
    Write-Host "Mac 安装包已在本机构建并验证  $directory"
    return $directory
}

function Publish-DockLocalMac([string]$Directory,$Record) {
    $version = $Record.version
    $files = @(Get-DockMacAssets $Directory $version -RequireKey)
    if (($files.Digest -join ',') -cne $Record.macDigests) { throw '本机 Mac 安装包与构建记录不符' }
    $signature = Join-Path $Directory "CodexDock-macos-arm64-$version.zip.sig"
    if (!$Record.local -and !(Test-Path -LiteralPath $signature) -and
        ![Console]::IsInputRedirected -and (Test-Path -LiteralPath "$HOME/CodexDock.dockkey")) {
        Assert-DockClean
        if ((Invoke-DockGit rev-parse HEAD) -ne $Record.commit) { throw '请在对应的发布提交签名' }
        Invoke-DockCargo run --locked --example publish '--' sign-mac $Directory $version
    }
    if (!$Record.local -and !(Test-Path -LiteralPath $signature)) {
        Write-Warning '本机安装包已保留，尚未签名。在本机交互终端运行 ./release.ps1 -MacOnly -Retry 继续。'
        return
    }
    $signed = @(Get-DockReleaseMacAssets $Record -LocalDirectory $Directory)
    if ($signed.Count -ne (5 + [int][bool]$Record.macIndex)) { throw 'Mac 签名包不完整' }
    $Record.macSigned = $true
    if (!(Get-DockLocalTag $version)) { Invoke-DockGit -c tag.gpgSign=false tag "v$version" $Record.commit }
    if ((Invoke-DockGit rev-parse "refs/tags/v$version") -cne $Record.commit) { throw 'Mac 发布标签冲突' }
    $Record.local = $true
    Save-DockReceipt $Record $Directory
    Write-Host "本机 Mac 发布及签名校验通过 v$version"
}
