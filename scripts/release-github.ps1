#requires -Version 7.2
. "$PSScriptRoot/github.ps1"
. "$PSScriptRoot/release-common.ps1"
. "$PSScriptRoot/macos-assets.ps1"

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

function Assert-DockAssets($Release, $Expected, [switch]$Partial) {
    $seen = @{}
    $mac = @{}
    foreach ($asset in $Release.assets) {
        $local = $Expected | Where-Object Name -CEQ $asset.name
        # Older public versions may have received Mac downloads separately.
        if (!$local -and !$Release.draft -and $Release.tag_name -cmatch '^v(\d+\.\d+\.\d+)$') {
            $prefix = [regex]::Escape("CodexDock-macos-arm64-$($Matches[1])")
            if ($asset.name -cmatch "^$prefix\.(zip|dmg)(\.sha256)?$" -and !$mac[$asset.name] -and
                $asset.state -eq 'uploaded' -and $asset.size -gt 0 -and $asset.digest -cmatch '^sha256:[0-9a-f]{64}$') {
                $mac[$asset.name] = $true
                continue
            }
        }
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
        if (!$current.draft -or $current.prerelease -or $current.tag_name -cne $Release.tag_name -or
            $current.target_commitish -ne $Release.target_commitish) { throw '草稿状态已改变' }
        if ($file.Name -cin $current.assets.name) { continue }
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

function Assert-DockLatest($Latest,[string]$Version) {
    if ($Latest -and ($Latest.tag_name -cnotmatch '^v\d+\.\d+\.\d+$' -or
        [version]$Latest.tag_name.Substring(1) -ge [version]$Version)) {
        throw "GitHub 已有 $($Latest.tag_name)，保留本机版本。请核对后用更高版本发布"
    }
}

function Sync-DockCommit([string]$Commit,[string]$Tag) {
    $target = Get-DockTag $Tag
    if ($target -and $target -ne $Commit) { throw "$Tag 已指向另一提交，禁止覆盖" }
    $head = Get-DockRemoteHead main
    $refs = @()
    if ($head -ne $Commit) {
        if (!$head) { throw '远端 main 不存在，请先核对仓库' }
        Invoke-DockGit fetch --no-tags origin main
        $head = Get-DockRemoteHead main
        # Never push newer local work when retrying an older package.
        if (Invoke-DockGit rev-list -1 $Commit --not $head) {
            if (Invoke-DockGit rev-list -1 $head --not $Commit) {
                throw '远端 main 已分叉，保留本地成果，合并远端改动并复测后发布新版本'
            }
            foreach ($id in @(Invoke-DockGit rev-list "$head..$Commit")) {
                Assert-DockPublic ((Invoke-DockGit log -1 --format=%B $id) -join ' ')
                Assert-DockPatch @("$id^",$id)
            }
            $refs += "$($Commit):refs/heads/main"
        }
    }
    if (!$target) { $refs += "$($Commit):refs/tags/$Tag" }
    if ($refs.Count) { Invoke-DockGit push --atomic origin @refs | Out-Host }
    if ((Get-DockTag $Tag) -ne $Commit) { throw '远端标签校验失败' }
    $head = Get-DockRemoteHead main
    if ($head -ne $Commit) { Invoke-DockGit merge-base --is-ancestor $Commit $head }
}

# Windows clients look for latest.json on the latest release, then fetch the
# EXE at its original version tag. Keep the last signed feed byte-for-byte.
function Get-DockMacOnlyAssets([string]$Directory, $Record) {
    if (!$Record.local -or !$Record.macOnly -or
        (Invoke-DockGit log -1 --format=%B $Record.commit) -cnotcontains '[skip ci]') {
        throw '缺少本机 Mac 签名或跳过 CI 的提交标记'
    }
    $mac = @(Get-DockReleaseMacAssets $Record -LocalDirectory $Directory)
    if ($mac.Count -ne (5 + [int][bool]$Record.macIndex)) { throw 'Mac 签名包不完整' }
    $base = "https://github.com/$DockRepo/releases/download"
    $scratch = Join-Path $DockRoot "target/previous-windows-$([guid]::NewGuid())"
    New-Item -Path $scratch -ItemType Directory | Out-Null
    $web = @{MaximumRedirection=5;TimeoutSec=120;ErrorAction='Stop'}
    Invoke-WebRequest @web -Uri "$base/v$($Record.previous)/latest.json" -OutFile "$scratch/latest.json"
    $previous = (Get-Content -Raw -LiteralPath "$scratch/latest.json" | ConvertFrom-Json).version
    if ($previous -cnotmatch '^\d+\.\d+\.\d+$' -or [version]$previous -gt [version]$Record.previous) {
        throw '上一版 Windows 更新清单无效'
    }
    $exe = "CodexDock-windows-x86_64-$previous.exe"
    Invoke-WebRequest @web -Uri "$base/v$previous/$exe" -OutFile "$scratch/$exe"
    Test-DockPackage $scratch $previous
    $feed = Get-DockAssets $scratch $previous | Where-Object Name -CEQ 'latest.json'
    if ($Record.windowsDigest -and $Record.windowsDigest -cne $feed.Digest) { throw '上一版 Windows 更新清单已变化' }
    $Record.windowsDigest = $feed.Digest
    $mac
    $feed
}

# Carry the previous signed Mac pointer, even across consecutive Windows releases.
# The ZIP stays at its own original tag. Never derive a Mac version from latest.json.
function Get-DockPreviousMacIndex($Record) {
    $dir = Join-Path $DockRoot "target/previous-mac-$([guid]::NewGuid())"
    New-Item -Path $dir -ItemType Directory | Out-Null
    $name = 'latest-macos-arm64.json'
    $url = "https://github.com/$DockRepo/releases/download/v$($Record.previous)/$name"
    Invoke-WebRequest -Uri $url -OutFile "$dir/$name" -MaximumRedirection 5 -TimeoutSec 60 -ErrorAction Stop
    if ((Get-Item -LiteralPath "$dir/$name").Length -gt 16KB) { throw 'Mac 更新清单过大' }
    $version = (Get-Content -Raw -LiteralPath "$dir/$name" | ConvertFrom-Json).version
    if ($version -cnotmatch '^\d+\.\d+\.\d+$' -or [version]$version -gt [version]$Record.previous) {
        throw '上一版 Mac 更新清单无效'
    }
    Get-DockMacIndexAsset $Record $dir $version -Carry
}

function Publish-DockGitHub([string]$Directory, $Record) {
    Assert-DockOrigin
    $sha = $Record.commit
    $version = $Record.version
    $tag = "v$version"
    if ($Record.windowsOnly -and (!$Record.local -or !(Test-DockWindowsOnly $sha))) {
        throw '仅发布 Windows 需要本机签名包和匹配的版本提交'
    }
    if ($Record.macOnly) {
        $expected = @(Get-DockMacOnlyAssets $Directory $Record)
    } else {
        $expected = @(Get-DockAssets $Directory $version)
        if ($Record.windowsOnly -and $Record.macIndex) { $expected += Get-DockPreviousMacIndex $Record }
    }
    $notes = (Invoke-DockGit show "$($sha):docs/releases/$version.md") -join [char]10
    if (!$notes.Trim()) { throw '缺少发布说明' }
    Assert-DockPublic $notes
    $release = Get-DockRelease $tag
    if ($release) {
        if ($release.prerelease -or $release.tag_name -cne $tag -or
            ($release.draft -and $release.target_commitish -ne $sha)) { throw '已有草稿或版本的目标不一致' }
        # Signed Mac releases are checked with their complete asset set below.
        if (!$release.draft -and !$Record.macSigned) { Assert-DockAssets $release $expected }
    }
    if (!$release -or $release.draft) {
        $latest = Invoke-DockApi 'releases/latest' -AllowMissing
        Assert-DockLatest $latest $version
        if (($Record.macOnly -or ($Record.windowsOnly -and $Record.macIndex)) -and
            $latest.tag_name -cne "v$($Record.previous)") { throw '上一版已变化，请核对单平台发布记录' }
        if ($latest) { $Record.previous = $latest.tag_name.Substring(1) }
    } elseif ((Get-DockTag $tag) -ne $sha) { throw '已发布标签指向其他提交' }

    Sync-DockCommit $sha $tag
    $Record.pushed = $true
    Save-DockReceipt $Record $Directory
    Write-Host "GitHub main 和 $tag 已同步"
    if ($Record.windowsOnly) {
        if ($release) { Assert-DockAssets $release $expected -Partial:$release.draft }
        Write-Host '已核对 Windows x64 安装包和更新清单'
    } elseif ($Record.macOnly) {
        if ($release) { Assert-DockAssets $release $expected -Partial:$release.draft }
        Write-Host '已核对本机 Mac 发布文件和上一版 Windows 更新清单'
    } elseif (!$release -or $release.draft -or $Record.macDigests -or $Record.dualPlatform -or $Record.macSigned) {
        # Only dual-platform releases need an artifact from the exact main push.
        $mac = @(Get-DockReleaseMacAssets $Record 720)
        if ($mac.Count -ne (4 + [int][bool]$Record.macSigned + [int][bool]$Record.macIndex)) { throw 'Mac 安装包或更新签名不完整，未公开发布' }
        $expected += $mac
        $Record | Add-Member -NotePropertyName dualPlatform -NotePropertyValue $true -Force
        Save-DockReceipt $Record $Directory
        if ($release) { Assert-DockAssets $release $expected -Partial:$release.draft }
        Write-Host "已核对 Windows x64 和 Mac arm64 共 $($expected.Count) 个附件。"
    }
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
    if ($release.draft) {
        $release = Send-DockAssets $release $expected
        if (!$release.draft -or $release.target_commitish -ne $sha -or
            (Get-DockTag $tag) -ne $sha) { throw '草稿或标签状态已变' }
        $now = Invoke-DockApi 'releases/latest' -AllowMissing
        Assert-DockLatest $now $version
        if ($now.tag_name -ne $latest.tag_name) { throw '发布期间 Latest 变化，请复核后重试' }
        $path = "releases/$($release.id)"
        try {
            $release = Invoke-DockApi $path PATCH @{draft=$false;prerelease=$false;make_latest='true'}
        } catch {
            $release = Invoke-DockApi $path
            if ($release.draft) { throw }
        }
    }
    if ($release.draft -or $release.prerelease -or $release.tag_name -cne $tag) { throw '正式版状态异常' }
    Assert-DockAssets $release $expected
    $Record.published = $true
    Save-DockReceipt $Record $Directory
    Write-Host "已公开 https://github.com/$DockRepo/releases/tag/$tag"
}
