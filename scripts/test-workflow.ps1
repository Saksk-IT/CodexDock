#requires -Version 7.2
# Exercise the shipped task scripts against two independent clones and a local bare remote.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('dock-flow-'+[guid]::NewGuid().ToString('N'))
$start = (Get-Location).Path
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
    # Override only the GitHub transport in this disposable fixture.
    @'
function Assert-DockOrigin {
    if ((Invoke-DockGit remote get-url origin) -notlike '*remote.git') { throw 'local git only' }
}
function Invoke-DockApi([string]$Path,[string]$Method='GET',$Data) {
    $db = Join-Path $root 'pr.json'
    if ($Path -eq 'issues/7') { return @{title='Test';state='open';labels=@()} }
    if ($Path -eq 'issues/7/labels') { return @{name=$Data.labels[-1]} }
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
    Invoke-TestGit add scripts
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
} finally {
    Set-Location -LiteralPath $start
    $real = (Resolve-Path -LiteralPath $root).Path
    if ($real -eq [IO.Path]::GetFullPath($root) -and (Split-Path $real -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\','/') -and
        (Split-Path $real -Leaf) -match '^dock-flow-[a-f0-9]{32}$' -and !(Get-Item -LiteralPath $real).LinkType) {
        Remove-Item -LiteralPath $real -Recurse -Force
    }
}
