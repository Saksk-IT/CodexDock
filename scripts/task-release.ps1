#requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('Rehearse','Probe','Publish')][string]$Mode='Rehearse',
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [string]$FromVersion,
    [ValidateRange(0,999999999)][int]$Issue=0
)
. "$PSScriptRoot/cloud-release.ps1"
Set-Location -LiteralPath $DockRoot
Assert-DockOrigin
Assert-DockClean
if ((Invoke-DockGit branch --show-current) -cne 'main') { throw '请在 main 发起云端工作流' }
Invoke-DockGit fetch origin --prune --tags
$sha = Invoke-DockGit rev-parse HEAD
if ($sha -cne (Invoke-DockGit rev-parse origin/main) -or $Version -cne (Get-DockVersion)) {
    throw '当前提交、远端 main 和指定版本需要一致'
}
if (!(Get-Content -Raw -LiteralPath "docs/releases/$Version.md").Trim()) { throw '缺少发布说明' }
$operation = $Mode.ToLowerInvariant()
$task = ''
if ($operation -eq 'publish') {
    if ($FromVersion -notmatch '^\d+\.\d+\.\d+$' -or [version]$FromVersion -ge [version]$Version) {
        throw '需要指定上一正式版'
    }
    $latest = Invoke-DockApi 'releases/latest'
    if ($latest.tag_name -cnotin @("v$FromVersion","v$Version")) { throw '最新正式版已变化' }
    if ((Get-DockCloudMode) -ne 'enabled' -and $latest.tag_name -cne "v$Version") { throw 'KMS 尚未启用' }
    if (!(Invoke-DockApi 'immutable-releases').enabled) { throw '仓库需要启用不可变发布' }
    $tag = Get-DockTag "v$Version"
    if ($tag -and $tag -cne $sha) { throw '同名标签指向其他提交' }
    $pr = @(Invoke-DockApi "commits/$sha/pulls" | Where-Object {
        $_.merged_at -and $_.merge_commit_sha -ceq $sha -and $_.base.ref -ceq 'main' -and
        $_.head.repo.full_name -ceq $DockRepo -and $_.head.ref -cmatch '^codex/([1-9]\d*)(-[a-z0-9-]+)?$'
    })
    if ($pr.Count -ne 1) { throw '找不到唯一的合并任务，无法自动登记发布结果' }
    $task = $pr[0].head.ref.Split('/')[1].Split('-')[0]
    if ($Issue -and $task -cne "$Issue") { throw '指定的任务与合并提交不符' }
} elseif ($Issue -or $FromVersion) {
    throw '仅正式发布接受上一版和任务编号'
} elseif ($operation -eq 'probe' -and (Get-DockCloudMode) -notin @('probe','enabled')) {
    throw 'KMS 尚未进入兼容性验证阶段'
}

$title = "CodexDock $operation v$Version $sha from[$FromVersion] issue[$task]"
$run = Get-DockMainRun 'release.yml' $sha $title
if (!$run -or ($run.status -eq 'completed' -and $run.conclusion -ne 'success')) {
    $pending = (Invoke-DockApi 'actions/workflows/release.yml/runs?branch=main&per_page=30').workflow_runs |
        Where-Object status -ne 'completed'
    if ($pending) { throw "另一个发布工作流正在运行 $($pending.html_url)" }
    Confirm-DockCloudBuild $sha
    $params = @{mode=$operation;version=$Version;previous="$FromVersion";commit=$sha;issue=$task}
    $run = Start-DockMainRun 'release.yml' $sha $params $title
}
Confirm-DockReleaseRun $run $sha $title $task
if ($operation -eq 'publish') {
    $latest = Invoke-DockApi 'releases/latest'
    if ($latest.tag_name -cne "v$Version" -or !$latest.immutable -or (Get-DockTag "v$Version") -cne $sha -or
        (Invoke-DockApi "issues/$task").state -ne 'closed') { throw '发布结果与任务状态未通过回读' }
    Invoke-DockGit fetch origin tag "v$Version"
    Write-Host "已核实 $($latest.html_url) $sha"
}
