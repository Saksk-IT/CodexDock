#requires -Version 7.2
# Dot-source from a checkout. Never write GitHub credentials to the repository or command line.
$ErrorActionPreference = 'Stop'
$DockRepo = 'Saksk-IT/CodexDock'
$DockRoot = Split-Path $PSScriptRoot -Parent
$DockHeaders = $null

function Invoke-DockGit {
    $out = git -c core.quotePath=false @args
    if ($LASTEXITCODE -ne 0) { throw "Git $($args[0]) 失败，请核对当前工作区与远端状态" }
    $out
}

function Assert-DockOrigin {
    foreach ($url in @((Invoke-DockGit remote get-url origin), (Invoke-DockGit remote get-url --push origin))) {
        if ($url -notmatch '^(https://github\.com/|git@github\.com:)Saksk-IT/CodexDock(\.git)?$') {
            throw 'origin 必须指向 Saksk-IT/CodexDock，已停止远端操作'
        }
    }
    if ((Invoke-DockGit rev-parse --show-toplevel) -ne $DockRoot.Replace('\','/')) {
        throw '请在当前工作目录运行其自身的项目脚本'
    }
}

function Get-DockHeaders {
    if (!$script:DockHeaders) {
        $token = $env:GH_TOKEN
        if (!$token) {
            $values = @{}
            @('protocol=https','host=github.com','') | git credential fill | ForEach-Object {
                $pair = $_.Split('=',2)
                if ($pair.Count -eq 2) { $values[$pair[0]] = $pair[1] }
            }
            if ($LASTEXITCODE -or !$values.password -or $values.host -ne 'github.com') {
                throw '请使用 Git Credential Manager 登录 GitHub 或为当前进程配置 GH_TOKEN'
            }
            $token = $values.password
        }
        $script:DockHeaders = @{Authorization="Bearer $token";Accept='application/vnd.github+json';'User-Agent'='CodexDock-maintainer'}
    }
    $script:DockHeaders
}

function Invoke-DockApi([string]$Path, [string]$Method='GET', $Data=$null, [string]$File, [switch]$AllowMissing) {
    $uri = "https://api.github.com/repos/$DockRepo/$Path"
    if ($Path -eq 'graphql') { $uri = 'https://api.github.com/graphql' }
    $opts = @{ Uri=$uri; Headers=(Get-DockHeaders); Method=$Method; MaximumRedirection=0
        SkipHttpErrorCheck=$true; StatusCodeVariable='code'; TimeoutSec=120; ErrorAction='Stop'
        DisableKeepAlive=$true }
    if ($File) {
        if ($Path -notmatch '^releases/\d+/assets$') { throw '无效的附件地址' }
        $name = [uri]::EscapeDataString([IO.Path]::GetFileName($File))
        $opts.Uri = "https://uploads.github.com/repos/$DockRepo/$Path" + "?name=$name"
        $opts.InFile = $File
        $opts.ContentType = if ($name.EndsWith('.json')) { 'application/json' } else { 'application/octet-stream' }
    } elseif ($null -ne $Data) {
        $opts.ContentType = 'application/json; charset=utf-8'
        $opts.Body = ConvertTo-Json -InputObject $Data -Depth 12 -Compress
    }
    for ($try=1; ; $try++) {
        try { $result = Invoke-RestMethod @opts } catch {
            if ($Method -ne 'GET' -or $try -ge 3) { throw }
            Start-Sleep -Seconds (2*$try)
            continue
        }
        if ($AllowMissing -and $code -eq 404) { return }
        if ($code -ge 200 -and $code -lt 300) {
            if ($Path -eq 'graphql' -and $result.errors) { throw $result.errors[0].message }
            return $result
        }
        if ($Method -ne 'GET' -or $code -lt 500 -or $try -ge 3) {
            throw "GitHub $Method $Path HTTP $code $($result.message)"
        }
        Start-Sleep -Seconds (2*$try)
    }
}

function Get-DockRemoteHead([string]$Branch) {
    $ref = "refs/heads/$Branch"
    $line = Invoke-DockGit ls-remote --heads origin $ref
    if ($line) { return $line.Split()[0] }
}

function Assert-DockClean {
    if (Invoke-DockGit status --porcelain --untracked-files=all) {
        throw '有未提交或未跟踪文件，请先核对任务归属并完成同步'
    }
}

function Set-DockStatus([int]$Issue, [string]$Status) {
    $url = "issues/$Issue"
    $task = Invoke-DockApi $url
    if ($task.pull_request) { throw '需要 Issue 编号' }
    $labels = @($task.labels | Where-Object { $_.name -notlike '状态/*' } | ForEach-Object name)
    $labels += "状态/$Status"
    $result = Invoke-DockApi "$url/labels" PUT @{labels=$labels}
    if ("状态/$Status" -notin $result.name) { throw '任务状态回读失败' }
}

function Wait-DockChecks([string]$Sha, [string]$Branch, [int]$Minutes=35, [ValidateSet('push','pull_request')][string]$Event='push') {
    $until = (Get-Date).AddMinutes($Minutes)
    $path = "actions/workflows/ci.yml/runs?head_sha=$Sha&branch=$([uri]::EscapeDataString($Branch))&event=$Event"
    do {
        $run = (Invoke-DockApi $path).workflow_runs | Where-Object { $_.head_sha -eq $Sha } |
            Sort-Object run_number -Descending | Select-Object -First 1
        if ($run.status -eq 'completed') {
            if ($run.conclusion -ne 'success') { throw "Windows CI 未通过 $($run.html_url)" }
            Write-Host "Windows CI $Event 通过 $($run.html_url)"
            return
        }
        if ($Minutes -gt 0) { Start-Sleep -Seconds 20 }
    } while ((Get-Date) -lt $until)
    throw "此提交的 Windows CI 尚未通过 $Sha"
}
