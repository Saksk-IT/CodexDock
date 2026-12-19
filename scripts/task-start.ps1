#requires -Version 7.2
[CmdletBinding(DefaultParameterSetName='new')]
param(
    [Parameter(Mandatory,ParameterSetName='new')][string]$Title,
    [Parameter(Mandatory,ParameterSetName='new')][string]$Goal,
    [Parameter(Mandatory,ParameterSetName='existing')][ValidateRange(1,2147483647)][int]$Issue
)
. "$PSScriptRoot/task-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Invoke-DockGit fetch origin --prune --tags
if (!$Issue) {
    Assert-DockPublic "$Title $Goal"
    $open = @(Invoke-DockApi 'issues?state=open&per_page=100')
    if ($open | Where-Object { $_.title -eq $Title }) { throw '已有同名任务，请使用已有编号' }
    $task = Invoke-DockApi 'issues' POST @{title=$Title;body=$Goal;labels=@('状态/待开发')}
    $Issue = $task.number
    Write-Host $task.html_url
} else {
    $task = Invoke-DockApi "issues/$Issue"
    if ($task.pull_request -or $task.state -ne 'open') { throw '需要开放的 Issue' }
}
if (Get-DockTaskBranch $Issue) { throw '已有任务分支，先查看进度并按接手流程继续' }
if ($task.labels.name -contains '状态/等待发布') { throw '此任务已合并，等待发版' }
$branch = "codex/$Issue"
$dir = New-DockTree $branch 'origin/main'
Push-Location -LiteralPath $dir
try {
    $record = [ordered]@{issue=$Issue;owner=(Get-DockOwner -Create);state='Active';done='已建立独立分支';tests='未运行';next='按 Issue 验收条件实施';blockers='无'}
    New-DockCheckpoint "chore: start task #$Issue" $record
    Push-DockCheckpoint $branch ''
} finally { Pop-Location }
