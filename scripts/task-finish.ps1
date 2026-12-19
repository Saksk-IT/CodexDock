#requires -Version 7.2
param([switch]$Merge)
. "$PSScriptRoot/task-common.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Assert-DockClean
$branch = Invoke-DockGit branch --show-current
if ($branch -notmatch '^codex/([1-9]\d*)(-[a-z0-9-]+)?$') { throw '请在任务分支执行' }
$issue = [int]$Matches[1]
Invoke-DockGit fetch origin --prune --tags
$sha = Invoke-DockGit rev-parse HEAD
$state = Get-DockCheckpoint HEAD
if (!$state -or $state.issue -ne $issue -or $state.owner -ne (Get-DockOwner) -or
    $state.state -ne 'Ready' -or $sha -ne (Get-DockRemoteHead $branch)) {
    throw '请在当前持有任务的工作区完成同步并标记 Ready'
}
Invoke-DockGit merge-base --is-ancestor origin/main HEAD
$pr = Get-DockTaskPr $branch
if (!$pr -or $pr.head.sha -ne $sha -or !$pr.body.Contains($sha)) { throw 'PR 与交接记录不一致' }
& "$PSScriptRoot/test-workflow.ps1"
& "$PSScriptRoot/test-release.ps1"
foreach ($cmd in @('test --locked','test --locked --example publish','build --locked')) {
    $params = $cmd.Split(' ')
    & "$PSScriptRoot/../dev.ps1" @params
    if ($LASTEXITCODE) { throw "本机验证失败 $cmd" }
}
Assert-DockClean
Wait-DockChecks $sha $branch
Wait-DockChecks $sha $branch -Event pull_request
if (!$Merge) { Write-Host "本机和远端检查通过，未合并 $($pr.html_url)"; return }
if ((Get-DockRemoteHead main) -ne (Invoke-DockGit rev-parse origin/main) -or
    (Get-DockRemoteHead $branch) -ne $sha) { throw '远端已变化，请重新同步、复测' }
if ($pr.draft) {
    $query = 'mutation($id: ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{isDraft}}}'
    $marked = Invoke-DockApi graphql POST @{query=$query;variables=@{id=$pr.node_id}}
    if ($marked.data.markPullRequestReadyForReview.pullRequest.isDraft -ne $false) { throw '草稿 PR 未转为待合并' }
}
$result = Invoke-DockApi "pulls/$($pr.number)/merge" PUT @{sha=$sha;merge_method='merge'}
if (!$result.merged) { throw 'PR 未合入，请检查必需检查结果' }
Invoke-DockGit fetch origin --prune --tags
Invoke-DockGit merge-base --is-ancestor $sha origin/main
Set-DockStatus $issue '等待发布'
Write-Host "已合入 $($result.sha)，请在主检出目录快进 main 并复测。仍需独立发版授权。"
