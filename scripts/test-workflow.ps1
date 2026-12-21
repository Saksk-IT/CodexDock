#requires -Version 7.2
# Isolated LOCALAPPDATA, stub Cargo, worktrees and a bare remote. No real key or network.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('dock-flow-'+[guid]::NewGuid().ToString('N'))
$start = (Get-Location).Path
$localAppData = $env:LOCALAPPDATA
New-Item -ItemType Directory -Path $root | Out-Null
function Invoke-TestGit {
    git -c user.name=Fixture -c user.email=fixture@localhost @args
    if ($LASTEXITCODE) { throw "git $($args[0]) failed" }
}
function Assert-Rejected([scriptblock]$Action,[string]$Reason) {
    try { & $Action } catch {
        if ($_.Exception.Message -like "*$Reason*") { return }
        throw
    }
    throw "Expected rejection for $Reason"
}
try {
    Set-Location -LiteralPath $root
    $env:LOCALAPPDATA = Join-Path $root 'fixture-data'
    $packages = "$env:LOCALAPPDATA/CodexDock/releases"
    $baseDir = Join-Path $root 'first'
    $featureDir = Join-Path $root 'feature work'
    Invoke-TestGit init --quiet --initial-branch=main first
    Copy-Item -LiteralPath $PSScriptRoot -Destination first/scripts -Recurse
    foreach ($file in 'merge.ps1','test.ps1','release.ps1') {
        Copy-Item -LiteralPath "$PSScriptRoot/../$file" -Destination first
    }
    Set-Location -LiteralPath $baseDir
    Invoke-TestGit config core.autocrlf input
    Invoke-TestGit config core.safecrlf false
    Set-Content -LiteralPath scripts/test-workflow.ps1,scripts/test-release.ps1 -Value '# fixture'
    Set-Content -LiteralPath Cargo.toml -Value 'version = "1.0.0"'
    Set-Content -LiteralPath Cargo.lock -Value @('name = "codexdock"','version = "1.0.0"','name = "other"','version = "1.0.0"')
    Set-Content -LiteralPath .gitignore -Value '/target/'
    New-Item -ItemType Directory -Path docs/releases | Out-Null
    Set-Content -LiteralPath docs/releases/1.0.0.md -Value 'first'
    Add-Content -LiteralPath scripts/release-common.ps1 -Value 'function Assert-DockBinary { }'
    Add-Content -LiteralPath scripts/release-github.ps1 -Value 'function Assert-DockOrigin { $transport.Add("attempt"); throw "fixture offline" }'
    @'
param([Parameter(ValueFromRemainingArguments=$true)][string[]]$CargoArgs)
$command = $CargoArgs -join ' '
$calls.Add($command)
if ($command -eq $failAt) { exit 1 }
if ($command -eq 'build --release --locked') {
    New-Item -ItemType Directory -Path target/release -Force | Out-Null
    Set-Content -LiteralPath target/release/codexdock.exe -Value 'MZ-fixture'
}
if ($command -like 'run * -- publish *') {
    $dir = $CargoArgs[-2]
    New-Item -ItemType Directory -Path $dir | Out-Null
    $v = Get-DockVersion
    Copy-Item -LiteralPath target/release/codexdock.exe -Destination "$dir/CodexDock-windows-x86_64-$v.exe"
    Set-Content -LiteralPath "$dir/latest.json" -Value (@{version=$v} | ConvertTo-Json)
}
if ($command -like 'run * -- promote *') {
    $dir = $CargoArgs[-3]
    $v = $CargoArgs[-2]
    $dest = Get-DockReleaseRoot
    Copy-Item -LiteralPath "$dir/latest.json","$dir/CodexDock-windows-x86_64-$v.exe" -Destination $dest
}
exit 0
'@ | Set-Content -LiteralPath dev.ps1
    Invoke-TestGit add -- .gitignore scripts release.ps1 test.ps1 dev.ps1 merge.ps1 Cargo.toml Cargo.lock docs
    Invoke-TestGit commit --quiet -m 'first'
    Invoke-TestGit tag v1.0.0
    $initial = Invoke-TestGit rev-parse HEAD
    Invoke-TestGit worktree add --quiet -b codex/offline $featureDir
    Set-Location -LiteralPath $featureDir
    Set-Content -LiteralPath change -Value 'work'
    Invoke-TestGit add -- change
    Invoke-TestGit commit --quiet -m 'feat: offline'
    $calls = [Collections.Generic.List[string]]::new()
    $transport = [Collections.Generic.List[string]]::new()
    $failAt = 'test --locked --all-targets'
    Assert-Rejected { & ./merge.ps1 } 'Cargo test 失败'
    if ((Invoke-TestGit rev-parse main) -ne $initial) { throw 'test failure changed main' }
    $failAt = ''
    Set-Content -LiteralPath "$baseDir/other" -Value 'other session'
    Assert-Rejected { & ./merge.ps1 } '未提交'
    if ((Get-Content -LiteralPath "$baseDir/other") -ne 'other session') { throw 'overwrote other files' }
    Invoke-TestGit -C $baseDir add -- other
    Invoke-TestGit -C $baseDir commit --quiet -m 'work on main'
    & ./merge.ps1
    if ((Invoke-TestGit rev-parse main) -ne (Invoke-TestGit rev-parse HEAD) -or
        !(Test-Path -LiteralPath "$baseDir/change") -or !(Test-Path -LiteralPath other)) { throw 'incomplete local merge' }
    Write-Host 'PASS offline merge, divergent main, dirty checkout and failed test'
    if ($IsWindows) {
        $before = Invoke-TestGit rev-parse main
        $failAt = 'test --locked --all-targets'
        Assert-Rejected { & ./release.ps1 -LocalOnly } 'Cargo test 失败'
        if ((Invoke-TestGit rev-parse main) -ne $before -or (Test-Path -LiteralPath $packages)) { throw 'published before tests' }
        $failAt = ''
        $status = & ./release.ps1 -LocalOnly
        Assert-Rejected { & ./release.ps1 -Version 1.0.1 -LocalOnly } '更高版本'
        $archive = "$packages/versions/1.0.1"
        if (!$status.local -or $status.published -or $status.version -ne '1.0.1' -or $transport.Count -or
            (Invoke-TestGit rev-parse v1.0.1) -ne (Invoke-TestGit rev-parse main) -or
            (Get-Content -LiteralPath Cargo.lock)[3] -ne 'version = "1.0.0"' -or
            (Get-Content -Raw -LiteralPath docs/releases/1.0.1.md) -notmatch 'feat: offline') { throw 'bad offline package' }
        Set-Location -LiteralPath $baseDir
        $status = & ./release.ps1 -Version 1.2.0 -WarningAction SilentlyContinue
        if (!$status.local -or $status.pushed -or $status.version -ne '1.2.0' -or $transport.Count -ne 1 -or
            (Invoke-TestGit branch --show-current) -ne 'main') { throw 'GitHub failure blocked local release' }
        $calls.Clear()
        $status = & ./release.ps1 -Retry -WarningAction SilentlyContinue
        $stored = & ./release.ps1 -Retry -Package $archive -WarningAction SilentlyContinue
        if ($calls.Count -ne 2 -or ($calls | Where-Object { $_ -notlike 'run * -- verify *' }) -or
            $stored.version -ne '1.0.1' -or $status.version -ne '1.2.0' -or $transport.Count -ne 3) { throw 'retry rebuilt or lost package' }
        Write-Host 'PASS automatic version, explicit version, offline publication and archive-only retry'
        Assert-Rejected { & ./release.ps1 -MacOnly -WindowsOnly -LocalOnly } '不能同时使用'
        Assert-Rejected { & ./release.ps1 -WindowsOnly -Retry -LocalOnly } '发布记录与 -WindowsOnly 不符'
        Set-Content -LiteralPath docs/releases/1.2.1.md -Value 'Windows only'
        Invoke-TestGit add -- docs/releases/1.2.1.md
        Invoke-TestGit commit --quiet -m 'docs: Windows only'
        $status = & ./release.ps1 -WindowsOnly -LocalOnly
        $receipt = Get-Content -Raw -LiteralPath "$packages/versions/1.2.1/release.json" | ConvertFrom-Json
        if (!$status.local -or !$receipt.windowsOnly -or $receipt.macSigned -or $receipt.dualPlatform -or
            (Invoke-TestGit log -1 --format=%B main) -cnotcontains '[skip ci]') { throw 'bad Windows-only archive' }
        $calls.Clear()
        $retry = & ./release.ps1 -Retry -LocalOnly
        if ($calls.Count -ne 1 -or !$retry.local -or $retry.commit -ne $status.commit) { throw 'Windows-only retry rebuilt' }
        Write-Host 'PASS Windows-only archive, skipped push workflows and automatic retry mode'
    }
    Set-Location -LiteralPath $baseDir
    . ./scripts/release-github.ps1
    if ($IsWindows -and (Get-DockMacUpgradeBase '1.2.1') -ne '1.2.0') { throw 'wrong previous Mac version' }
    Invoke-TestGit init --quiet --bare --initial-branch=main "$root/remote.git"
    Invoke-TestGit remote add origin "$root/remote.git"
    Invoke-TestGit push --quiet origin "$($initial):refs/heads/main"
    $head = Invoke-TestGit rev-parse main
    Sync-DockCommit $head 'v2.0.0'
    Sync-DockCommit $head 'v2.0.0'
    Assert-Rejected { Sync-DockCommit $initial 'v2.0.0' } '禁止覆盖'
    Assert-Rejected { Assert-DockLatest @{tag_name='v2.0.1'} '2.0.0' } '更高版本'
    Invoke-TestGit clone --quiet "$root/remote.git" "$root/second"
    Invoke-TestGit -C "$root/second" commit --allow-empty --quiet -m 'remote work'
    Invoke-TestGit -C "$root/second" push --quiet origin main
    Invoke-TestGit commit --allow-empty --quiet -m 'local work'
    $ours = Invoke-TestGit rev-parse main
    Assert-Rejected { Sync-DockCommit $ours 'v2.0.1' } '分叉'
    if ((Get-DockTag 'v2.0.1') -or (Invoke-TestGit rev-parse main) -ne $ours) { throw 'changed local or remote refs' }
    Write-Host 'PASS atomic sync, retry, tag conflict and two-machine divergence'
    if ($IsMacOS) {
        Set-Content -LiteralPath docs/releases/1.0.1.md -Value 'Mac only'
        New-DockVersion -MacOnly
        $sha = Invoke-TestGit rev-parse HEAD
        New-DockVersion -MacOnly
        if ((Invoke-TestGit rev-parse HEAD) -ne $sha -or (Get-DockVersion) -ne '1.0.1' -or
            (Invoke-TestGit log -1 --format=%B) -cnotcontains '[skip ci]') { throw 'Mac retry changed release or enabled CI' }
        Write-Host 'PASS local Mac version preparation and skipped push workflows'
    }
} finally {
    $env:LOCALAPPDATA = $localAppData
    Set-Location -LiteralPath $start
    $real = (Resolve-Path -LiteralPath $root).Path
    if ($real -eq [IO.Path]::GetFullPath($root) -and (Split-Path $real -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\','/') -and
        (Split-Path $real -Leaf) -match '^dock-flow-[a-f0-9]{32}$' -and !(Get-Item -LiteralPath $real).LinkType) {
        Remove-Item -LiteralPath $real -Recurse -Force
    }
}
exit 0
