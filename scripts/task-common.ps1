#requires -Version 7.2
. "$PSScriptRoot/github.ps1"
$DockStates = @{Active='开发中'; Paused='已暂停'; Blocked='阻塞'; Testing='测试中'; Ready='等待合并'}

function Get-DockTaskBranch([int]$Issue) {
    $lines = @(Invoke-DockGit ls-remote --heads origin "refs/heads/codex/$Issue" "refs/heads/codex/$Issue-*")
    if ($lines.Count -gt 1) { throw "任务 #$Issue 存在多个远程分支，请核实归属" }
    if ($lines.Count) {
        $name = $lines[0].Split()[1].Substring(11)
        if ($name -cnotmatch "^codex/$Issue(-[a-z0-9-]+)?$") { throw '远程分支名异常' }
        return $name
    }
}

function Get-DockTaskPr([string]$Branch) {
    $name = [uri]::EscapeDataString("Saksk-IT:$Branch")
    $prs = @(Invoke-DockApi "pulls?state=open&base=main&head=$name")
    if ($prs.Count -gt 1) { throw '关联 PR 不唯一' }
    if ($prs.Count) {
        if ($prs[0].head.repo.full_name -ne $DockRepo -or $prs[0].head.ref -ne $Branch) {
            throw 'PR 来源与任务分支不一致'
        }
        return $prs[0]
    }
}

function Get-DockOwner([switch]$Create) {
    # A random public identifier per worktree. Never use the machine name or user path.
    $file = Invoke-DockGit rev-parse --path-format=absolute --git-path dock-owner
    if ($Create -and !(Test-Path -LiteralPath $file)) {
        [IO.File]::WriteAllText($file, [guid]::NewGuid().ToString('N'))
    }
    if (Test-Path -LiteralPath $file) {
        $id = [IO.File]::ReadAllText($file)
        if ($id -cmatch '^[0-9a-f]{32}$') { return $id }
        throw '本地任务标识损坏'
    }
}

function Get-DockCheckpoint([string]$Ref) {
    $note = (Invoke-DockGit log -1 '--format=%(trailers:key=Dock-Handoff,valueonly)' $Ref) -join ''
    if ($note) {
        $state = $note | ConvertFrom-Json
        if ($state.owner -cnotmatch '^[0-9a-f]{32}$' -or !$DockStates.ContainsKey($state.state)) {
            throw '交接记录无效'
        }
        return $state
    }
}

function Assert-DockPublic([string]$Text) {
    if ($Text -match '(?i)-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|(?:gh[pousr]_|github_pat_|\bsk-(?:proj-)?)[\w-]{20,}|eyJ[\w-]{16,}\.[\w-]{16,}\.[\w-]+|[a-z]:[\\/]+Users[\\/]+[^\\/\s]+|://[^/\s]+:[^/\s]+@|(?:access_token|refresh_token|api_key|client_secret)["\s]*[:=]\s*["''][a-zA-Z0-9._/-]{24,}') {
        throw '发现疑似凭据或私人路径，已停止同步。请检查新增内容'
    }
}

function Assert-DockPatch([string[]]$Range) {
    $files = @(Invoke-DockGit diff --no-renames --name-only --diff-filter=ACMRT @Range --)
    foreach ($path in $files) {
        if ($path -match '(^|/)(\.tools|\.reference|\.dev-data|\.claude|target|dist|profiles|accounts|instances)/|(^|/)(auth\.json|\.env(?:\..*)?|credentials\.json|config\.toml)$|\.(sqlite.*|key|pem|dpapi|pfx|log|exe|bak|bgra|pdb)$') {
            throw "不允许公开此文件 $path"
        }
    }
    $patch = Invoke-DockGit diff --no-ext-diff --no-textconv --no-renames -U0 @Range --
    Assert-DockPublic (($patch | Where-Object { $_ -match '^\+' }) -join [Environment]::NewLine)
}

function New-DockCheckpoint([string]$Message, $Record) {
    $payload = ConvertTo-Json -InputObject $Record -Depth 4 -Compress
    Assert-DockPublic "$Message $payload"
    Invoke-DockGit -c user.name=Codex -c user.email=codex@localhost commit --allow-empty -m $Message -m "Dock-Handoff: $payload" | Out-Host
}

function Sync-DockRecord([string]$Branch, [string]$Sha, $Record) {
    $issue = $Record.issue
    $status = $DockStates[$Record.state]
    $handoff = if ($Record.state -eq 'Paused') {'已停止写入，可接手'} else {'不可接手'}
    $summary = @"
<!-- dock-start -->
## 开发进度 · #$issue

| 项目 | 当前记录 |
| --- | --- |
| 状态 | $status · $handoff |
| 工作区代号 | $($Record.owner.Substring(0,8)) |
| 分支 | $Branch |
| 已核实提交 | $Sha |

- 已完成　$($Record.done)
- 验证情况　$($Record.tests)
- 下一步　$($Record.next)
- 阻塞与注意事项　$($Record.blockers)
<!-- dock-end -->
"@
    if ((Get-DockRemoteHead $Branch) -ne $Sha) { throw '远端提交已变化，禁止覆盖交接记录' }
    $pr = Get-DockTaskPr $Branch
    if (!$pr) {
        $task = Invoke-DockApi "issues/$issue"
        $pr = Invoke-DockApi 'pulls' POST @{title=$task.title;body="Refs #$issue"+[Environment]::NewLine*2+$summary;head=$Branch;base='main';draft=$true}
    } else {
        if ($pr.head.sha -ne $Sha) { throw 'PR 尚未指向最新提交，请稍后重试同步' }
        $body = [string]$pr.body
        $start = $body.IndexOf('<!-- dock-start -->')
        $end = $body.IndexOf('<!-- dock-end -->')
        if ($start -ge 0 -and $end -gt $start) {
            $body = $body.Substring(0,$start) + $summary + $body.Substring($end+'<!-- dock-end -->'.Length)
        } else {
            $body = $body.TrimEnd()+[Environment]::NewLine*2+$summary
        }
        $pr = Invoke-DockApi "pulls/$($pr.number)" PATCH @{body=$body}
    }
    Set-DockStatus $issue $status
    $readback = Invoke-DockApi "pulls/$($pr.number)"
    if ($readback.head.sha -ne $Sha -or !$readback.body.Contains($Sha) -or (Get-DockRemoteHead $Branch) -ne $Sha) {
        throw '远端发生变化，未确认交接成功。重新获取任务状态'
    }
    Write-Host "已同步 #$issue $Sha $handoff $($pr.html_url)"
}

function New-DockTree([string]$Branch, [string]$Base) {
    $dir = Join-Path $DockRoot ('.claude/worktrees/' + $Branch.Substring(6))
    if (Test-Path -LiteralPath $dir) { throw "工作目录已存在，请先核对 $dir" }
    Invoke-DockGit worktree add --no-track -b $Branch -- $dir $Base | Out-Host
    Write-Host "工作目录 $dir"
    return $dir
}

function Push-DockCheckpoint([string]$Branch, [string]$Expected) {
    $head = Invoke-DockGit rev-parse HEAD
    $actual = Get-DockRemoteHead $Branch
    if (($actual ?? '') -ne ($Expected ?? '')) {
        throw '远端已被另一工作区更新，保留本地提交，禁止强推'
    }
    Invoke-DockGit push -u origin "HEAD:refs/heads/$Branch" | Out-Host
    if ((Get-DockRemoteHead $Branch) -ne $head) { throw '推送后提交号不一致' }
    Sync-DockRecord $Branch $head (Get-DockCheckpoint HEAD)
}
