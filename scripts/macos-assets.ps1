#requires -Version 7.2

# Extract only the four versioned files. Nothing from the archive is executed.
function Expand-DockMacBuild([string]$Path,[string]$Directory,[string]$Version,[string]$Digest) {
    if ($Digest -cnotmatch '^sha256:[0-9a-f]{64}$' -or
        $Digest -ne "sha256:$((Get-FileHash -LiteralPath $Path).Hash)") { throw 'Mac 构建归档摘要不符' }
    $names = @('dmg','dmg.sha256','zip','zip.sha256' | ForEach-Object { "CodexDock-macos-arm64-$Version.$_" })
    $archive = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        if ($archive.Entries.Count -ne 4) { throw 'Mac 构建归档内容异常' }
        foreach ($name in $names) {
            $entry = $archive.GetEntry($name)
            if (!$entry -or $entry.Name -cne $name -or $entry.Length -le 0 -or $entry.Length -gt 60MB) {
                throw "Mac 构建归档缺少有效的 $name"
            }
        }
        [IO.Directory]::CreateDirectory($Directory) | Out-Null
        foreach ($name in $names) {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry($name), (Join-Path $Directory $name), $false)
        }
    } finally { $archive.Dispose() }
}

function Get-DockMacBuild([string]$Version,[string]$Commit) {
    $root = Join-Path (Get-DockReleaseRoot) "macos/$Version/$Commit"
    $dir = Join-Path $root 'arm64'
    if (Test-Path -LiteralPath $dir -PathType Container) { return $dir }
    # Select by source workflow, event and exact tagged commit, independently of CI status.
    $query = "actions/workflows/macos.yml/runs?branch=main&head_sha=$Commit&event=push&per_page=10"
    $runs = (Invoke-DockApi $query).workflow_runs | Where-Object {
        $_.head_sha -ceq $Commit -and $_.head_branch -ceq 'main' -and $_.event -ceq 'push' -and
        $_.head_repository.full_name -eq $DockRepo
    }
    $product = foreach ($run in $runs) {
        (Invoke-DockApi "actions/runs/$($run.id)/artifacts").artifacts | Where-Object {
            $_.name -ceq 'CodexDock-macos-arm64' -and !$_.expired -and $_.workflow_run.head_sha -ceq $Commit
        }
    }
    $item = $product | Select-Object -First 1
    if (!$item) { throw "尚无 v$Version 对应的主分支 Mac 安装包。构建完成后复用原版本补传。" }
    $api = "https://api.github.com/repos/$DockRepo/actions/artifacts/$($item.id)/zip"
    $response = Invoke-WebRequest -Uri $api -Headers (Get-DockHeaders) -MaximumRedirection 0 -SkipHttpErrorCheck -ErrorAction SilentlyContinue
    $url = $response.Headers.Location | Select-Object -First 1
    if (!$url -or ([uri]$url).Scheme -ne 'https') { throw '未收到 Mac 构建归档地址' }
    $staging = Join-Path $root ([guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($staging) | Out-Null
    $path = Join-Path $staging 'source.zip'
    # Do not forward GitHub authorization or print the temporary signed URL.
    try { Invoke-WebRequest -Uri $url -OutFile $path -TimeoutSec 150 }
    catch { throw 'Mac 构建归档下载失败，请重试' }
    $files = Join-Path $staging 'arm64'
    Expand-DockMacBuild $path $files $Version $item.digest
    [IO.Directory]::Move($files, $dir)
    return $dir
}
