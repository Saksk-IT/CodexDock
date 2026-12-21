#requires -Version 7.2
$ErrorActionPreference = 'Stop'
$DockRoot = Split-Path $PSScriptRoot -Parent

function Invoke-DockGit {
    $out = git -c core.quotePath=false @args
    if ($LASTEXITCODE -ne 0) {
        if ($args[0] -eq 'diff' -and $args -contains '--check') { $out | Out-Host }
        throw "Git $($args[0]) 失败，请核对工作区与提交"
    }
    $out
}

function Assert-DockClean {
    if (Invoke-DockGit status --porcelain --untracked-files=all) {
        throw '有未提交或未跟踪文件，请先核对任务归属并提交'
    }
}

function Assert-DockPublic([string]$Text) {
    if ($Text -match '(?i)-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|(?:gh[pousr]_|github_pat_|\bsk-(?:proj-)?)[\w-]{20,}|eyJ[\w-]{16,}\.[\w-]{16,}\.[\w-]+|[a-z]:[\\/]+Users[\\/]+[^\\/\s]+|://[^/\s]+:[^/\s]+@|(?:access_token|refresh_token|api_key|client_secret)["\s]*[:=]\s*["''][a-zA-Z0-9._/-]{24,}') {
        throw '发现疑似凭据或私人路径，已停止同步。请检查新增内容'
    }
}

function Assert-DockAddedLines([string[]]$Patch) {
    # Both offline desktop tests use the same dummy auth.json from the public
    # Windows fixture in v0.5.12. Match only the complete, unchanged Rust line.
    $sample = 'br#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-' + 'offline-dock-fixture"}"#,'
    $desktopTest = $false
    $added = foreach ($line in $Patch) {
        if (!$line.StartsWith('+')) { continue }
        if ($line.StartsWith('+++ ')) {
            $desktopTest = $line -cin '+++ b/src/macos/link.rs','+++ b/src/launch/bridge_test.rs'
        }
        if ($desktopTest -and $line.Substring(1).Trim().Equals($sample, [StringComparison]::Ordinal)) { continue }
        $line
    }
    Assert-DockPublic ($added -join [Environment]::NewLine)
}

function Assert-DockPatch([string[]]$Range) {
    $files = @(Invoke-DockGit diff --no-renames --name-only --diff-filter=ACMRT @Range --)
    foreach ($path in $files) {
        if ($path -match '(^|/)(\.tools|\.reference|\.dev-data|\.claude|target|dist|profiles|accounts|instances)/|(^|/)(auth\.json|\.env(?:\..*)?|credentials\.json|config\.toml)$|\.(sqlite.*|key|dockkey|bundle|pem|dpapi|pfx|log|exe|bak|bgra|pdb)$') {
            throw "不允许公开此文件 $path"
        }
    }
    $patch = Invoke-DockGit diff --no-ext-diff --no-textconv --no-renames --dst-prefix=b/ -U0 @Range --
    Assert-DockAddedLines $patch
}

function Invoke-DockCargo {
    & "$DockRoot/dev.ps1" @args | Out-Host
    if ($LASTEXITCODE) { throw "Cargo $($args[0]) 失败" }
}

function Assert-DockMain([string]$Commit) {
    Assert-DockClean
    if ((Invoke-DockGit branch --show-current) -cne 'main' -or (Invoke-DockGit rev-parse HEAD) -ne $Commit) {
        throw 'main 已变动，请核对后复测'
    }
}

function Get-DockMainDirectory {
    foreach ($line in (Invoke-DockGit worktree list --porcelain)) {
        if ($line.StartsWith('worktree ')) { $directory = $line.Substring(9) }
        if ($line -ceq 'branch refs/heads/main') { return $directory }
    }
}

function Merge-DockMain([scriptblock]$Prepare) {
    $branch = Invoke-DockGit branch --show-current
    if (!$branch) { throw '请先切换到本地分支' }
    Assert-DockClean
    $base = Invoke-DockGit rev-parse refs/heads/main
    $main = Get-DockMainDirectory
    if ($main) {
        Push-Location -LiteralPath $main
        try { Assert-DockMain $base } finally { Pop-Location }
    }
    if ($branch -cne 'main') {
        # Resolve any divergence on the feature branch, never in another working tree.
        Invoke-DockGit -c user.name=Codex -c user.email=codex@localhost merge --no-edit $base | Out-Host
        Assert-DockClean
    }
    if ($Prepare) { & $Prepare | Out-Host }
    Assert-DockClean
    $sha = Invoke-DockGit rev-parse HEAD
    if ($branch -cne 'main') { Assert-DockPatch @($base,$sha) }
    & "$DockRoot/test.ps1" | Out-Host
    Assert-DockClean
    if ((Invoke-DockGit rev-parse HEAD) -ne $sha -or (Invoke-DockGit branch --show-current) -cne $branch) {
        throw '测试期间分支或提交已变化，请复测'
    }
    if (!$main) {
        Invoke-DockGit switch main | Out-Host
        $main = $DockRoot
    }
    Push-Location -LiteralPath $main
    try {
        if ($branch -cne 'main') {
            Assert-DockMain $base
            Invoke-DockGit merge --ff-only $sha | Out-Host
        }
        Assert-DockMain $sha
        Write-Host "本机 main 已包含通过测试的提交 $sha"
    } finally { Pop-Location }
    return $main
}
