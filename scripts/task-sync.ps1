#requires -Version 7.2
[CmdletBinding(DefaultParameterSetName='save')]
param(
    [Parameter(ParameterSetName='save')][ValidateSet('Active','Testing','Blocked','Paused','Ready')][string]$State='Active',
    [Parameter(Mandatory,ParameterSetName='save')][string]$Done,
    [Parameter(Mandatory,ParameterSetName='save')][string]$Tests,
    [Parameter(Mandatory,ParameterSetName='save')][string]$Next,
    [Parameter(ParameterSetName='save')][string]$Blockers='无',
    [Parameter(ParameterSetName='save')][string]$Message,
    [Parameter(ParameterSetName='save')][string[]]$Files,
    [Parameter(Mandatory,ParameterSetName='retry')][switch]$Retry
)
. "$PSScriptRoot/task-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
$branch = Invoke-DockGit branch --show-current
if ($branch -cnotmatch '^codex/([1-9]\d*)(-[a-z0-9-]+)?$') { throw '请在编号任务工作目录执行' }
$issue = [int]$Matches[1]
$owner = Get-DockOwner
if (!$owner) { throw '本工作目录未认领任务，请使用 task-start 或 task-resume' }
Invoke-DockGit fetch origin --prune --tags
$remote = Get-DockRemoteHead $branch
$head = Invoke-DockGit rev-parse HEAD
if ($remote) {
    Invoke-DockGit merge-base --is-ancestor $remote HEAD
    $old = Get-DockCheckpoint $remote
    if ($old.issue -ne $issue) { throw '远端交接记录不匹配' }
    if (!(Invoke-DockGit rev-list -1 $remote --not origin/main)) { throw '任务已合入 main，请核对发布状态' }
    if ($Retry -and $head -eq $remote -and $old.owner -eq $owner) {
        Assert-DockClean
        Sync-DockRecord $branch $head $old
        return
    }
    if ($old.state -eq 'Paused') {
        # Only retry this worktree's interrupted, direct claim on the same pause.
        $claim = Get-DockCheckpoint HEAD
        if (!$Retry -or $claim.state -ne 'Active' -or $claim.owner -ne $owner -or
            (Invoke-DockGit rev-parse 'HEAD^') -ne $remote -or
            (Invoke-DockGit diff --name-only $remote HEAD) -or
            (Invoke-DockGit log -1 --format=%s) -ne "chore: resume task #$issue") {
            throw '本机已暂停，仅可通过 task-resume 领取'
        }
        $pr = Get-DockTaskPr $branch
        if ($pr.head.sha -ne $remote -or !$pr.body.Contains($remote)) { throw '暂停记录未核实' }
    } elseif ($old.owner -ne $owner) { throw '其他设备持有此任务' }
} elseif (!$Retry -or (Invoke-DockGit log -1 --format=%s) -ne "chore: start task #$issue") {
    throw '远端任务分支不存在，请检查初次推送是否中断'
}
$base = if ($remote) { $remote } else { 'origin/main' }
foreach ($commit in @(Invoke-DockGit rev-list "$base..HEAD" --not origin/main)) {
    Assert-DockPatch @("$commit^",$commit)
    Assert-DockPublic ((Invoke-DockGit log -1 --format=%B $commit) -join ' ')
}
if ($Retry) {
    Assert-DockClean
    $record = Get-DockCheckpoint HEAD
    if ($record.owner -ne $owner -or $record.issue -ne $issue) { throw '未找到本任务可重试的交接记录' }
} else {
    foreach ($field in @($Done,$Tests,$Next,$Blockers,$Message)) {
        if ($field -match '[\r\n]|<!--|\|') { throw '交接内容请使用单行纯文本' }
    }
    if (Invoke-DockGit diff --cached --name-only) { throw '已有暂存内容，请先核对归属并单独提交' }
    if ($Files) {
        foreach ($f in $Files) {
            if ([IO.Path]::IsPathRooted($f) -or $f -match '(^|[\\/])\.\.?([\\/]|$)' -or
                (Test-Path -LiteralPath $f -PathType Container)) { throw '仅允许明确指定仓库内的相对文件名' }
        }
        Invoke-DockGit --literal-pathspecs add -- @Files
    }
    if ((Invoke-DockGit diff --name-only) -or (Invoke-DockGit ls-files --others --exclude-standard)) {
        throw '尚有未列出的工作，请核对并保留，不能声明已同步'
    }
    Invoke-DockGit diff --cached --check
    Assert-DockPatch @('--cached')
    if (!$Message) { $Message = "chore: $State checkpoint for #$issue" }
    $record = [ordered]@{issue=$issue;owner=$owner;state=$State;done=$Done;tests=$Tests;next=$Next;blockers=$Blockers}
    New-DockCheckpoint $Message $record
}
Push-DockCheckpoint $branch $remote
