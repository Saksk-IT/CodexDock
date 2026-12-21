#requires -Version 7.2
. "$PSScriptRoot/local.ps1"

function Get-DockVersion {
    $line = Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "(\d+\.\d+\.\d+)"$'
    if (@($line).Count -ne 1) { throw 'Cargo.toml 需要唯一的正式版本号' }
    $line.Matches[0].Groups[1].Value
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

function Test-DockPackage([string]$Directory, [string]$Version, [string]$Commit) {
    $params = @('run','--locked','--example','publish','--','verify',$Directory,$Version)
    if ($Commit) { $params += $Commit }
    Invoke-DockCargo @params
}

function Get-DockReleaseRoot {
    if ($IsMacOS -and !$env:LOCALAPPDATA) {
        return Join-Path $HOME 'Library/Application Support/CodexDockPublisher/releases'
    }
    if (!$env:LOCALAPPDATA) { throw '在非 Windows 系统请用 -Retry -Package 指定签名包目录' }
    Join-Path $env:LOCALAPPDATA 'CodexDock/releases'
}

function Get-DockLocalTag([string]$Version) {
    Invoke-DockGit tag -l "v$Version"
}

function Test-DockWindowsOnly([string]$Commit) {
    $body = @(Invoke-DockGit log -1 --format=%B $Commit)
    if ($body -cnotcontains '[windows-only]') { return $false }
    if ($body -cnotcontains '[skip ci]') { throw '仅发布 Windows 的提交缺少跳过 CI 的标记' }
    return $true
}

function Get-DockMacUpgradeBase([string]$Version) {
    # A Windows-only tag has a Windows index but no Mac updater to test from.
    while (Test-DockWindowsOnly "v$Version") {
        $prior = (Invoke-DockGit show "v$Version^:Cargo.toml" | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches.Groups[1].Value
        if (!$prior -or [version]$prior -ge [version]$Version) { throw '无法确定 Mac 上一版' }
        $Version = $prior
    }
    return $Version
}

function New-DockVersion([string]$Requested,[switch]$MacOnly,[switch]$WindowsOnly) {
    $old = Get-DockVersion
    $current = [version]$old
    # A previous attempt may have stopped after preparing a version but before signing.
    $prepared = (Invoke-DockGit log -1 --format=%s '-G^version = "' -- Cargo.toml) -ceq "chore: prepare v$old"
    if (!$Requested -and $prepared -and !(Get-DockLocalTag $old)) { return }
    if (!$Requested) { $Requested = "$($current.Major).$($current.Minor).$($current.Build + 1)" }
    if ($Requested -cnotmatch '^\d+\.\d+\.\d+$' -or ([version]$Requested).ToString() -cne $Requested -or
        ($Requested.Split('.') | Where-Object { [int]$_ -gt 65535 }) -or
        [version]$Requested -lt $current -or (Get-DockLocalTag $Requested)) {
        throw "请使用未发布的更高版本，当前为 $old"
    }
    if ($Requested -eq $old -and !$prepared) { throw "请指定高于 $old 的版本" }
    if ($Requested -eq $old) { return }
    $dir = Get-DockReleaseRoot
    if (Test-Path -LiteralPath "$dir/latest.json") {
        $latest = Get-Content -Raw -LiteralPath "$dir/latest.json" | ConvertFrom-Json
        if ([version]$latest.version -ge [version]$Requested) { throw '本机已有相同或更高版本，请检查 -Retry' }
    }
    $path = "docs/releases/$Requested.md"
    $newFiles = @('Cargo.toml','Cargo.lock',$path)
    $changes = @{}
    foreach ($name in @('Cargo.toml','Cargo.lock')) {
        $text = Get-Content -Raw -LiteralPath $name
        $prefix = if ($name -eq 'Cargo.lock') { 'name = "codexdock"\r?\n' } else { '' }
        $pattern = [regex]('(?m)^('+$prefix+'version = ")'+[regex]::Escape($old)+'"(?=\r?$)')
        if ($pattern.Matches($text).Count -ne 1) { throw "$name 项目版本不唯一或不一致" }
        $changes[$name] = $pattern.Replace($text,('$'+'{1}'+$Requested+'"'))
    }
    if (Test-Path -LiteralPath $path) {
        $notes = Get-Content -Raw -LiteralPath $path
        if (!$notes -or !$notes.Trim()) { throw '发布说明为空' }
        Assert-DockPublic $notes
    } elseif ($MacOnly) {
        throw "请先在 $path 写明本次仅发布 Mac 安装包"
    } elseif ($WindowsOnly) {
        throw "请先在 $path 写明本次仅发布 Windows 安装包"
    } else {
        $range = if (Get-DockLocalTag $old) { "v$old..HEAD" } else { 'HEAD' }
        $lines = @(Invoke-DockGit log --no-merges --format=%s -40 $range |
            Where-Object { $_ -and $_ -notmatch '^chore: (prepare v|start task|resume task|[a-z]+ checkpoint)' } |
            Select-Object -Unique | ForEach-Object { "- $_" })
        if (!$lines.Count) { $lines = @("- 更新 Windows x64 免安装版至 $Requested。") }
        $changes[$path] = (@("## CodexDock $Requested",'') + $lines + @(
            '',"Mac · Apple Silicon 请选择 CodexDock-macos-arm64-$Requested.dmg 或 ZIP 并核对同名 SHA-256 文件。默认采用 ad hoc 签名，未经 Apple 公证。",
            '',"Mac 0.5.7 起可在关于与更新中下载并验签，退出时安装。ZIP 的 .sig 文件供工作台自动验证。更早版本需先手动替换应用。",
            '',"Windows x64 可在设置中检查更新，或下载 CodexDock-windows-x86_64-$Requested.exe，退出旧版后替换。",'')) -join [char]10
        Assert-DockPublic $changes[$path]
    }
    foreach ($name in $changes.Keys) { [IO.File]::WriteAllText((Join-Path $DockRoot $name),$changes[$name]) }
    Invoke-DockGit add -- @newFiles
    Invoke-DockGit diff --cached --check
    Assert-DockPatch @('--cached')
    $extra = @()
    if ($MacOnly) { $extra = @('-m','[skip ci]') }
    if ($WindowsOnly) { $extra = @('-m','[windows-only]','-m','[skip ci]') }
    Invoke-DockGit -c user.name=Codex -c user.email=codex@localhost commit -m "chore: prepare v$Requested" @extra -- @newFiles | Out-Host
}

function Save-DockReceipt($Record,[string]$Directory) {
    $file = Join-Path $Directory 'release.json'
    $tmp = "$file.$([guid]::NewGuid()).tmp"
    [IO.File]::WriteAllText($tmp,($Record | ConvertTo-Json))
    [IO.File]::Move($tmp,$file,$true)
}

function Read-DockReceipt([string]$Directory, [switch]$MacOnly) {
    $record = Get-Content -Raw -LiteralPath "$Directory/release.json" | ConvertFrom-Json
    if ($record.version -cnotmatch '^\d+\.\d+\.\d+$' -or $record.commit -cnotmatch '^[0-9a-f]{40}$' -or
        $record.previous -cnotmatch '^\d+\.\d+\.\d+$' -or [version]$record.previous -ge [version]$record.version) {
        throw '无效的发布记录'
    }
    Invoke-DockGit merge-base --is-ancestor $record.commit refs/heads/main
    if ((Get-DockLocalTag $record.version) -and
        (Invoke-DockGit rev-parse "refs/tags/v$($record.version)") -ne $record.commit) { throw '本地标签指向其他提交' }
    $toml = Invoke-DockGit show "$($record.commit):Cargo.toml"
    if ($toml -cnotcontains ('version = "'+$record.version+'"')) { throw '发布记录与源码版本不同' }
    if ([bool]$record.macOnly -ne [bool]$MacOnly) { throw '请核对发布记录与 -MacOnly 参数' }
    if ([bool]$record.windowsOnly -ne (Test-DockWindowsOnly $record.commit) -or
        ($record.windowsOnly -and ($MacOnly -or $record.dualPlatform -or $record.macSigned -or $record.macDigests))) {
        throw 'Windows 发布范围与版本提交或存档不符'
    }
    if ($MacOnly) {
        if (!$record.built -or !$record.macDigests -or ($record.local -and !$record.macSigned) -or
            (Invoke-DockGit log -1 --format=%B $record.commit) -cnotcontains '[skip ci]') {
            throw '缺少本机 Mac 构建摘要、签名要求或跳过 CI 的提交标记'
        }
    } else {
        Test-DockPackage $Directory $record.version $record.commit
    }
    return $record
}

function Publish-DockLocal([string]$Directory,$Record) {
    $version = $Record.version
    $sha = $Record.commit
    $local = Get-DockReleaseRoot
    if (!(Get-DockLocalTag $version)) {
        Invoke-DockGit -c tag.gpgSign=false tag "v$version" $sha
    }
    if ((Invoke-DockGit rev-parse "refs/tags/v$version") -ne $sha) { throw '本地标签冲突' }
    Invoke-DockCargo run --locked --example publish '--' promote $Directory $version $sha
    Test-DockPackage $local $version
    $Record.local = $true
    Save-DockReceipt $Record $Directory
    Write-Host "本机发布及签名校验通过 v$version  $sha  $Directory"
}

function Assert-DockBinary($Binary, [string]$Version) {
    if ($Binary.VersionInfo.ProductName -ne 'CodexDock' -or $Binary.VersionInfo.ProductVersion -ne $Version) {
        throw '构建产物与 Cargo.toml 不一致'
    }
    Assert-DockBuildPaths ([IO.File]::ReadAllBytes($Binary.FullName))
}

function New-DockPackage {
    $sha = Invoke-DockGit rev-parse HEAD
    Assert-DockMain $sha
    $onlyWindows = Test-DockWindowsOnly $sha
    $version = Get-DockVersion
    $directory = Join-Path (Get-DockReleaseRoot) "versions/$version"
    if (Test-Path -LiteralPath "$directory/release.json") { throw "已有 v$version 的记录，请用 -Retry" }
    $bump = Invoke-DockGit log -1 --format=%H '-G^version = "' -- Cargo.toml
    $prior = (Invoke-DockGit show "$bump^:Cargo.toml" | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches.Groups[1].Value
    if (!$prior -or [version]$prior -ge [version]$version) { throw '无法确定上一版，请核对版本提交' }
    $notes = Get-Content -Raw -LiteralPath "docs/releases/$version.md"
    if (!$notes.Trim()) { throw '发布说明为空' }
    Assert-DockPublic $notes
    Invoke-DockReleaseBuild
    $binary = Get-Item -LiteralPath 'target/release/codexdock.exe'
    Assert-DockBinary $binary $version
    Assert-DockMain $sha
    Invoke-DockCargo run --locked --example publish '--' publish $directory $sha
    $record = [pscustomobject]@{ version=$version; commit=$sha; previous=$prior; local=$false
        pushed=$false; published=$false; verified=$false; upgraded=$false; windowsOnly=$onlyWindows
        dualPlatform=(!$onlyWindows); macDigests=$null; macSigned=(!$onlyWindows); macIndex=$true }
    Test-DockPackage $directory $version $sha
    $exe = Get-DockAssets $directory $version | Where-Object Name -like '*.exe'
    if ($exe.Digest -ne "sha256:$((Get-FileHash -LiteralPath $binary.FullName).Hash)") { throw '已签名产物与构建不一致' }
    Assert-DockMain $sha
    Save-DockReceipt $record $directory
    Publish-DockLocal $directory $record
    return $directory
}
