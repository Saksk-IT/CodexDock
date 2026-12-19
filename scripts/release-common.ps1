#requires -Version 7.2
. "$PSScriptRoot/github.ps1"

function Get-DockVersion {
    $line = Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "(\d+\.\d+\.\d+)"$'
    if (@($line).Count -ne 1) { throw 'Cargo.toml 需要唯一的正式版本号' }
    $line.Matches[0].Groups[1].Value
}

function Invoke-DockCargo {
    & "$DockRoot/dev.ps1" @args | Out-Host
    if ($LASTEXITCODE) { throw "Cargo $($args[0]) 失败" }
}

function Invoke-DockReleaseBuild {
    # Rust panic locations may otherwise expose absolute cargo registry paths.
    # Unit separators keep the complete prefix together even with spaces in it.
    $savedFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $flags = foreach ($prefix in @($env:USERPROFILE,$DockRoot,$env:CARGO_HOME)) {
            if ($prefix) {
                "--remap-path-prefix=$prefix=/build"
                "--remap-path-prefix=$($prefix.Replace('\','/'))=/build"
            }
        }
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
        Invoke-DockCargo build --release --locked
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $savedFlags
    }
}

function Assert-DockBuildPaths([byte[]]$Bytes) {
    $text = [Text.Encoding]::ASCII.GetString($Bytes).Replace([string][char]0,'')
    if ($text -match '[a-z]:[\\/]Users[\\/]') { throw '构建产物中发现个人目录，已停止签名' }
}

function Get-DockTag([string]$Tag) {
    $line = Invoke-DockGit ls-remote --tags origin "refs/tags/$Tag"
    if ($line) { $line.Split()[0] }
}

function Get-DockRelease([string]$Tag) {
    # The authenticated list includes unpublished drafts.
    $items = @(Invoke-DockApi 'releases?per_page=100' | Where-Object tag_name -eq $Tag)
    if ($items.Count -gt 1) { throw "重复的 Release $Tag，请先核对草稿" }
    if ($items.Count) { return $items[0] }
    Invoke-DockApi "releases/tags/$Tag" -AllowMissing
}

function Get-DockAssets([string]$Directory, [string]$Version) {
    foreach ($name in @("CodexDock-windows-x86_64-$Version.exe",'latest.json')) {
        $item = Get-Item -LiteralPath (Join-Path $Directory $name)
        [pscustomobject]@{
            Name=$name
            Path=$item.FullName
            Size=$item.Length
            Digest='sha256:'+(Get-FileHash -Algorithm SHA256 -LiteralPath $item.FullName).Hash.ToLowerInvariant()
        }
    }
}

function Assert-DockAssets($Release, $Expected, [switch]$Partial) {
    $seen = @{}
    foreach ($asset in $Release.assets) {
        $local = $Expected | Where-Object Name -CEQ $asset.name
        if (!$local -or $seen[$asset.name] -or $asset.state -ne 'uploaded' -or
            $asset.size -ne $local.Size -or $asset.digest -ne $local.Digest) {
            throw "附件异常，保留原文件并停止发布 $($asset.name)"
        }
        $seen[$asset.name] = $true
    }
    if (!$Partial -and $seen.Count -ne $Expected.Count) { throw 'Release 附件不完整' }
}

function Send-DockAssets($Release, $Expected) {
    $path = "releases/$($Release.id)"
    foreach ($file in $Expected) {
        $current = Invoke-DockApi $path
        Assert-DockAssets $current $Expected -Partial
        if ($file.Name -cin $current.assets.name) { continue }
        if (!$current.draft -or $current.tag_name -ne $Release.tag_name) { throw '草稿状态已改变' }
        Write-Host "正在上传 $($file.Name)"
        try {
            Invoke-DockApi "$path/assets" POST -File $file.Path | Out-Null
        } catch {
            # A broken response does not mean the server discarded the upload.
            $readback = Invoke-DockApi $path
            if ($file.Name -cnotin $readback.assets.name) { throw }
            Assert-DockAssets $readback $Expected -Partial
        }
    }
    $complete = Invoke-DockApi $path
    Assert-DockAssets $complete $Expected
    if ($complete.tag_name -cne $Release.tag_name -or $complete.prerelease) { throw 'Release 目标异常' }
    $complete
}

function Test-DockPackage([string]$Directory) {
    Invoke-DockCargo run --locked --example publish '--' verify $Directory
}
