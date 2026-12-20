#requires -Version 7.2
# Exercise the shipped task scripts against two independent clones and a local bare remote.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('dock-flow-'+[guid]::NewGuid().ToString('N'))
$start = (Get-Location).Path
$localAppData = $env:LOCALAPPDATA
New-Item -ItemType Directory -Path $root | Out-Null
function Invoke-TestGit {
    git @args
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
    Invoke-TestGit init --bare --initial-branch=main remote.git
    Invoke-TestGit init --initial-branch=main first
    Copy-Item -LiteralPath $PSScriptRoot -Destination first/scripts -Recurse
    # Exercise the real merge and release entry points without recursive tests or a real signer.
    Copy-Item -LiteralPath "$PSScriptRoot/../release.ps1" -Destination first
    Set-Content -LiteralPath first/scripts/test-workflow.ps1,first/scripts/test-release.ps1 -Value '# fixture'
    Set-Content -LiteralPath first/Cargo.toml -Value 'version = "1.0.1"'
    New-Item -ItemType Directory -Path first/docs/releases | Out-Null
    Set-Content -LiteralPath first/docs/releases/1.0.1.md -Value 'fixture'
    @'
param([Parameter(ValueFromRemainingArguments=$true)][string[]]$CargoArgs)
$command = $CargoArgs -join ' '
$calls.Add($command)
if ($command -eq $failAt) { exit 1 }
exit 0
'@ | Set-Content -LiteralPath first/dev.ps1
    @'
function Assert-DockOrigin {
    if ((Invoke-DockGit remote get-url origin) -notlike '*remote.git') { throw 'local git only' }
}
function Invoke-DockApi([string]$Path,[string]$Method='GET',$Data,[switch]$AllowMissing) {
    $db = Join-Path $root 'pr.json'
    if ($Path -eq 'issues/7') { return @{title='Test';state='open';labels=@()} }
    if ($Path -eq 'issues/7/labels') { return @{name=$Data.labels[-1]} }
    if ($Path -eq 'pulls/8/merge' -and $Method -eq 'PUT') {
        if ($Data.sha -ne (Get-DockRemoteHead 'codex/7')) { throw 'wrong merge commit' }
        if (!$simulateMerge) { throw 'fixture reached merge' }
        Invoke-DockGit "--git-dir=$root/remote.git" update-ref refs/heads/main $Data.sha
        return @{merged=$true;sha=$Data.sha}
    }
    if ($Path -eq 'releases/latest') {
        return @{tag_name='v1.0.0';assets=@(Get-DockAssets "$env:LOCALAPPDATA/CodexDock/releases" '1.0.0')}
    }
    if ($Path -in 'releases?per_page=100','releases/tags/v1.0.1') { return }
    if ($Path -notlike 'pulls*') { throw "Unexpected API $Path" }
    if ($Method -ne 'GET') { [IO.File]::WriteAllText($db,$Data.body) }
    if (Test-Path -LiteralPath $db) {
        [pscustomobject]@{number=8;body=[IO.File]::ReadAllText($db);head=@{
            ref='codex/7';repo=@{full_name=$DockRepo};sha=(Get-DockRemoteHead 'codex/7')}}
    }
}
'@ | Add-Content -LiteralPath first/scripts/github.ps1
    Set-Location first
    Invoke-TestGit config --local user.name Tests
    Invoke-TestGit config --local user.email tests@localhost
    Invoke-TestGit add scripts dev.ps1 release.ps1 Cargo.toml docs
    Invoke-TestGit commit -qm fixture
    $remote = Join-Path $root remote.git
    Invoke-TestGit remote add origin $remote
    Invoke-TestGit push origin main
    Invoke-TestGit clone --quiet $remote ../second
    & ./scripts/task-start.ps1 -Issue 7
    $a = Join-Path $root 'first/.claude/worktrees/7'
    $b = Join-Path $root 'second/.claude/worktrees/7'
    Assert-Rejected { & "$root/second/scripts/task-resume.ps1" -Issue 7 } '未确认已暂停'
    Set-Location -LiteralPath $a
    $progress = @{Done='界面完成';Tests='单元测试通过';Next='验证升级'}
    Set-Content -LiteralPath auth.json -Value '{}'
    Assert-Rejected { & ./scripts/task-sync.ps1 @progress -Files auth.json } '不允许公开'
    Invoke-TestGit restore --staged -- auth.json
    Remove-Item -LiteralPath auth.json
    Set-Content -LiteralPath hello.txt -Value 'ok'
    & ./scripts/task-sync.ps1 -State Paused -Files hello.txt @progress
    $paused = git rev-parse HEAD
    & ./scripts/task-sync.ps1 -Retry
    if ($paused -ne (git rev-parse HEAD)) { throw 'retry created an extra commit' }
    & "$root/second/scripts/task-resume.ps1" -Issue 7
    if (!(Test-Path -LiteralPath "$b/hello.txt")) { throw 'missing file on second device' }
    Assert-Rejected { & "$a/scripts/task-sync.ps1" @progress } 'Git merge-base'
    Set-Location -LiteralPath $b
    & ./scripts/task-sync.ps1 -State Paused @progress
    & "$a/scripts/task-resume.ps1" -Issue 7
    if ((git -C $a rev-parse HEAD) -ne (git -C $remote rev-parse refs/heads/codex/7)) { throw 'handoff mismatch' }
    Write-Host 'PASS two-clone handoff, paused retry, stale writer, sensitive file exclusion'

    # Any request for an Actions run fails in the mock above. Local failures must still stop both commands.
    Set-Location -LiteralPath $a
    & ./scripts/task-sync.ps1 -State Ready @progress
    $calls = [Collections.Generic.List[string]]::new()
    $failAt = 'test --locked'
    Assert-Rejected { & ./scripts/task-finish.ps1 -Merge } '本机验证失败'
    $calls.Clear()
    $failAt = ''
    Assert-Rejected { & ./scripts/task-finish.ps1 -Merge } 'fixture reached merge'
    if (($calls -join ',') -ne 'test --locked,test --locked --example publish,build --locked') { throw 'missing merge tests' }

    Set-Location -LiteralPath "$root/first"
    Add-Content -LiteralPath .git/info/exclude -Value '/.claude/worktrees/'
    $env:LOCALAPPDATA = Join-Path $root 'fixture-data'
    $packages = "$env:LOCALAPPDATA/CodexDock/releases"
    $publisher = "$env:LOCALAPPDATA/CodexDockPublisher"
    New-Item -ItemType Directory -Path $packages,$publisher | Out-Null
    Set-Content -LiteralPath "$packages/CodexDock-windows-x86_64-1.0.0.exe","$packages/latest.json","$publisher/signing-key.dpapi" -Value 'fixture'
    $failAt = 'test --locked --example publish'
    Assert-Rejected { & ./release.ps1 -FromVersion 1.0.0 } 'Cargo test 失败'
    $calls.Clear()
    $failAt = 'build --release --locked'
    Assert-Rejected { & ./release.ps1 -FromVersion 1.0.0 } 'Cargo build 失败'
    if (($calls -join ',') -ne "test --locked,test --locked --example publish,$failAt") { throw 'missing release tests' }
    Write-Host 'PASS local test failures stop merge and release, passing tests proceed without Actions'

    Set-Location -LiteralPath $a
    Assert-Rejected { & ./scripts/task-finish.ps1 -PublishFrom 1.0.0 } '同时指定'
    Assert-Rejected { & ./scripts/task-finish.ps1 -Merge -PublishFrom 1.0.1 } '更高的版本'
    $simulateMerge = $true
    $calls.Clear()
    Assert-Rejected { & ./scripts/task-finish.ps1 -Merge -PublishFrom 1.0.0 } 'Cargo build 失败'
    if ((git -C "$root/first" rev-parse main) -ne (git -C $a rev-parse HEAD) -or
        ($calls -join ',') -ne "test --locked,test --locked --example publish,build --locked,test --locked,test --locked --example publish,$failAt") {
        throw 'merged checkout or local checks did not match'
    }
    Write-Host 'PASS merge continues into local release at the tested commit without a second command'
} finally {
    $env:LOCALAPPDATA = $localAppData
    Set-Location -LiteralPath $start
    $real = (Resolve-Path -LiteralPath $root).Path
    if ($real -eq [IO.Path]::GetFullPath($root) -and (Split-Path $real -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\','/') -and
        (Split-Path $real -Leaf) -match '^dock-flow-[a-f0-9]{32}$' -and !(Get-Item -LiteralPath $real).LinkType) {
        Remove-Item -LiteralPath $real -Recurse -Force
    }
}

# The last expected build failure leaves LASTEXITCODE at 1. Report success to
# the Actions PowerShell wrapper only after every assertion and cleanup passed.
exit 0
