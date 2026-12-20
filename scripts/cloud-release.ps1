#requires -Version 7.2
. "$PSScriptRoot/release-common.ps1"

function Get-DockCloudMode {
    $mode = (Invoke-DockApi 'actions/variables/DOCK_KMS_MODE').value
    if ($mode -cnotin @('legacy','probe','enabled')) { throw '无法确定签名模式，已停止' }
    $mode
}

function Get-DockMainRun([string]$Workflow,[string]$Sha,[string]$Title) {
    $path = "actions/workflows/$Workflow/runs?branch=main&head_sha=$Sha&per_page=100"
    (Invoke-DockApi $path).workflow_runs | Where-Object {
        $_.head_sha -ceq $Sha -and $_.head_branch -ceq 'main' -and
        $_.event -in @('push','workflow_dispatch') -and (!$Title -or $_.display_title -ceq $Title)
    } | Sort-Object run_number -Descending | Select-Object -First 1
}

function Start-DockMainRun([string]$Workflow,[string]$Sha,[hashtable]$Inputs,[string]$Title) {
    if ((Get-DockRemoteHead main) -cne $Sha) { throw '远端 main 已变化，请先核对' }
    $payload = @{ref='main';return_run_details=$true}
    if ($Inputs) { $payload.inputs = $Inputs }
    $last = Get-DockMainRun $Workflow $Sha $Title
    if ($last -and $last.status -ne 'completed') { return $last }
    try {
        $result = Invoke-DockApi "actions/workflows/$Workflow/dispatches" POST $payload
    } catch {
        # A transport failure can happen after GitHub has already queued the workflow.
        $failure = $_
    }
    if ($result.workflow_run_id) { return Invoke-DockApi "actions/runs/$($result.workflow_run_id)" }
    for ($i=0; $i -lt 6; $i++) {
        Start-Sleep -Seconds 5
        $run = Get-DockMainRun $Workflow $Sha $Title
        if ($run -and $run.id -ne $last.id) { return $run }
    }
    if ($failure) { throw $failure }
    throw '未确认工作流编号，请先核实 Actions 记录，避免重复发起'
}

function Wait-DockMainRun($Run,[string]$Sha,[string]$Workflow,[string]$Title) {
    $until = (Get-Date).AddMinutes(50)
    Write-Host "核对 $Workflow $($Run.html_url)"
    do {
        if (!$Run.id -or $Run.head_sha -cne $Sha -or $Run.head_branch -cne 'main' -or
            $Run.path -cne ".github/workflows/$Workflow" -or $Run.repository.full_name -cne $DockRepo -or
            ($Title -and $Run.display_title -cne $Title)) { throw '工作流来源或请求不一致' }
        if ($Run.status -eq 'completed') {
            if ($Run.conclusion -ne 'success') { throw "云端检查未通过 $($Run.html_url)" }
            return $Run
        }
        Start-Sleep -Seconds 15
        $Run = Invoke-DockApi "actions/runs/$($Run.id)"
    } while ((Get-Date) -lt $until)
    throw "云端仍在处理，请用相同命令续查 $($Run.html_url)"
}

function Test-DockRetainedBuild($Run,[string]$Sha) {
    $name = "windows-x64-$Sha-$($Run.run_attempt)"
    $items = (Invoke-DockApi "actions/runs/$($Run.id)/artifacts?name=$name").artifacts
    @($items | Where-Object { $_.name -ceq $name -and !$_.expired -and $_.digest -match '^sha256:[a-f0-9]{64}$' }).Count -eq 1
}

function Confirm-DockCloudBuild([string]$Sha) {
    $ci = Get-DockMainRun 'ci.yml' $Sha
    if ($ci) {
        $ci = Wait-DockMainRun $ci $Sha 'ci.yml'
        if (Test-DockRetainedBuild $ci $Sha) { return }
    }
    $ci = Start-DockMainRun 'ci.yml' $Sha @{}
    $ci = Wait-DockMainRun $ci $Sha 'ci.yml'
    if (!(Test-DockRetainedBuild $ci $Sha)) { throw 'Windows CI 没有可核验的构建产物' }
}

function Confirm-DockReleaseRun($Run,[string]$Sha,[string]$Title,[string]$Issue) {
    $run = Wait-DockMainRun $Run $Sha 'release.yml' $Title
    $jobs = (Invoke-DockApi "actions/runs/$($run.id)/jobs?filter=latest&per_page=100").jobs
    $required = @('plan','verify')
    if ($Issue) { $required += 'report' }
    foreach ($name in $required) {
        if (@($jobs | Where-Object { $_.name -ceq $name -and $_.conclusion -eq 'success' }).Count -ne 1) {
            throw "缺少成功的 $name 任务，请核对 $($run.html_url)"
        }
    }
    Write-Host "通过 $($run.html_url)"
}
