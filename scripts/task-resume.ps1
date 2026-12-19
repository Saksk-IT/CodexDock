#requires -Version 7.2
param([Parameter(Mandatory)][ValidateRange(1,2147483647)][int]$Issue)
. "$PSScriptRoot/task-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Invoke-DockGit fetch origin --prune --tags
$branch = Get-DockTaskBranch $Issue
if (!$branch) { throw '没有远端任务分支，请检查 Issue 及已合并 PR' }
$remote = Invoke-DockGit rev-parse "origin/$branch"
$record = Get-DockCheckpoint $remote
$pr = Get-DockTaskPr $branch
if ($record.issue -ne $Issue -or $record.state -ne 'Paused' -or !$pr -or
    $pr.head.sha -ne $remote -or !$pr.body.Contains($remote)) {
    throw '未确认已暂停或交接记录与远端不符。请原设备先完成同步，禁止覆盖其他设备'
}
$record | Format-List
if ((Invoke-DockGit branch --show-current) -eq $branch) {
    Assert-DockClean
    Invoke-DockGit merge --ff-only "origin/$branch"
    $dir = $DockRoot
} else {
    $dir = New-DockTree $branch "origin/$branch"
}
Push-Location -LiteralPath $dir
try {
    if ((Invoke-DockGit rev-parse HEAD) -ne $remote) { throw '本地存在额外提交，请人工核对' }
    $record.owner = Get-DockOwner -Create
    $record.state = 'Active'
    New-DockCheckpoint "chore: resume task #$Issue" $record
    # Concurrent claims have the same parent and distinct owner IDs. A normal
    # non-force push lets only the first claim win.
    Push-DockCheckpoint $branch $remote
} finally { Pop-Location }
