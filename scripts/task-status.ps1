#requires -Version 7.2
. "$PSScriptRoot/task-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Invoke-DockGit status -sb
Invoke-DockGit worktree list
Invoke-DockGit fetch origin --prune --tags
foreach ($ref in @(Invoke-DockGit for-each-ref '--format=%(refname:short)' refs/remotes/origin/codex/)) {
    $record = Get-DockCheckpoint $ref
    $sha = Invoke-DockGit rev-parse $ref
    $pr = Get-DockTaskPr $ref.Substring(7)
    $mine = ($record.owner -and $record.owner -eq (Get-DockOwner))
    [pscustomobject]@{Branch=$ref;Commit=$sha;State=$record.state;CurrentWorktreeOwns=$mine;Done=$record.done;Tests=$record.tests
        Next=$record.next;Blockers=$record.blockers;Url=$pr.html_url
        CanResume=($record.state -eq 'Paused' -and $pr -and $pr.head.sha -eq $sha -and $pr.body.Contains($sha))}
}
@(Invoke-DockApi 'issues?state=open&per_page=100').Where({!$_.pull_request}) |
    Select-Object number,title,@{n='Status';e={$_.labels.name -join ', '}} | Format-Table
