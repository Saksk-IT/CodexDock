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

function Get-DockMacBuild([string]$Version,[string]$Commit,[int]$WaitSeconds=0) {
    $root = Join-Path (Get-DockReleaseRoot) "macos/$Version/$Commit"
    $dir = Join-Path $root 'arm64'
    if (Test-Path -LiteralPath $dir -PathType Container) { return $dir }
    # Select by source workflow, event and exact tagged commit, independently of CI status.
    $query = "actions/workflows/macos.yml/runs?branch=main&head_sha=$Commit&event=push&per_page=10"
    $deadline = [DateTime]::UtcNow.AddSeconds($WaitSeconds)
    do {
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
        if ($item) { break }
        if ([DateTime]::UtcNow -ge $deadline) {
            throw "尚无 v$Version 对应的 Mac 安装包。已保留本机签名包，请在构建完成后用 -Retry 续传。"
        }
        Write-Host "正在获取 v$Version 对应的 Apple Silicon 安装包，两个平台将一起公开。"
        Start-Sleep -Seconds 20
    } while ($true)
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
    Get-DockMacAssets $files $Version | Out-Null
    [IO.Directory]::Move($files, $dir)
    return $dir
}

function Get-DockMacAssets([string]$Directory,[string]$Version,[switch]$RequireKey) {
    if (!$Directory -or (Get-Item -LiteralPath $Directory -Force).LinkType) { throw 'Mac 构建目录无效' }
    foreach ($suffix in 'dmg','zip') {
        $name = "CodexDock-macos-arm64-$Version.$suffix"
        $path = Join-Path $Directory $name
        $parts = foreach ($part in @("$path.sha256",$path)) {
            $f = Get-Item -LiteralPath $part -Force
            if ($f.LinkType -or $f.PSIsContainer -or !$f.Length -or $f.Length -gt 60MB -or $f.Name -cne (Split-Path $part -Leaf)) {
                throw 'Mac 安装包或校验文件异常'
            }
            [pscustomobject]@{Name=$f.Name;Path=$f.FullName;Size=$f.Length
                Digest='sha256:'+(Get-FileHash -LiteralPath $part).Hash.ToLowerInvariant()}
        }
        $sum = $parts[1].Digest.Substring(7)
        if ((Get-Content -LiteralPath "$path.sha256" -Raw).Trim() -cne "$sum  $name") { throw "摘要不符 $name" }
        if ($suffix -eq 'dmg') {
            $disk = [IO.File]::OpenRead($path)
            try {
                if ($disk.Length -lt 512) { throw 'Mac 磁盘映像不完整' }
                $disk.Seek(-512,[IO.SeekOrigin]::End) | Out-Null
                $marker = [byte[]]::new(4)
                if ($disk.Read($marker,0,4) -ne 4 -or [Text.Encoding]::ASCII.GetString($marker) -cne 'koly') {
                    throw 'Mac 磁盘映像格式不符'
                }
            } finally { $disk.Dispose() }
        } else {
            $app = [IO.Compression.ZipFile]::OpenRead($path)
            try {
                if ($RequireKey) {
                    $entry = $app.GetEntry('CodexDock.app/Contents/Resources/update.pub')
                    if (!$entry -or $entry.Length -gt 128) { throw '缺少 Mac 更新公钥' }
                    $reader = [IO.StreamReader]::new($entry.Open())
                    try {
                        $public = [IO.File]::ReadAllText((Join-Path $DockRoot 'assets/update.pub')).Trim()
                        if ($reader.ReadToEnd().Trim() -cne $public) { throw 'Mac 更新公钥不匹配' }
                    } finally { $reader.Dispose() }
                }
                foreach ($entry in 'MacOS/CodexDock','Helpers/codexdock') {
                    $exe = $app.GetEntry("CodexDock.app/Contents/$entry")
                    if (!$exe -or $exe.Length -lt 32) { throw "缺少 Mac 可执行文件 $entry" }
                    $reader = [IO.BinaryReader]::new($exe.Open())
                    try {
                        if ($reader.ReadUInt32() -ne 4277009103 -or $reader.ReadUInt32() -ne 16777228) {
                            throw "Mac 安装包架构不符 $entry"
                        }
                    } finally { $reader.Dispose() }
                }
            } finally { $app.Dispose() }
        }
        $parts
    }
}

# Derive the Mac pointer from its signed ZIP, or verify an unmodified pointer
# carried by a Windows-only release. Old receipts keep their original file set.
function Get-DockMacIndexAsset($Record,[string]$Directory,[string]$Version,[switch]$Carry) {
    $name = 'latest-macos-arm64.json'
    $path = Join-Path $Directory $name
    if ((Test-Path -LiteralPath $path) -and (Get-Item -LiteralPath $path -Force).LinkType) {
        throw 'Mac 更新清单路径无效'
    }
    $action = if ($Carry) { 'verify-mac-index' } else { 'mac-index' }
    Invoke-DockCargo run --locked --example publish '--' $action $Directory $Version
    $file = Get-Item -LiteralPath $path -Force
    if ($file.LinkType -or $file.PSIsContainer -or !$file.Length -or $file.Length -gt 16KB) { throw 'Mac 更新清单无效' }
    $digest = 'sha256:' + (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
    if ($Record.macIndexDigest -and $Record.macIndexDigest -cne $digest) { throw 'Mac 更新清单已变化' }
    $Record | Add-Member -NotePropertyName macIndexDigest -NotePropertyValue $digest -Force
    [pscustomobject]@{Name=$name;Path=$path;Size=$file.Length;Digest=$digest}
}

function Get-DockReleaseMacAssets($Record,[int]$WaitSeconds=0,[string]$LocalDirectory) {
    if ($Record.macOnly) {
        if (!$LocalDirectory -or !$Record.macDigests) { throw '缺少本机 Mac 签名包目录或摘要' }
        $dir = $LocalDirectory
    } else {
        $dir = Get-DockMacBuild $Record.version $Record.commit $WaitSeconds
    }
    $assets = @(Get-DockMacAssets $dir $Record.version -RequireKey:($Record.macOnly -or $Record.macSigned))
    if ($assets.Count -ne 4) { throw 'Mac 安装包不完整' }
    $identities = ($assets.Digest -join ',')
    if ($Record.macDigests -and $Record.macDigests -cne $identities) {
        throw '同一版本的 Mac 文件已变化，请还原原始构建归档'
    }
    $Record | Add-Member -NotePropertyName macDigests -NotePropertyValue $identities -Force
    $assets
    if ($Record.macOnly -or $Record.macSigned) {
        $file = Join-Path $dir "CodexDock-macos-arm64-$($Record.version).zip.sig"
        if (Test-Path -LiteralPath $file) {
            if ((Get-Item -LiteralPath $file -Force).LinkType) { throw 'Mac 签名文件路径无效' }
            Invoke-DockCargo run --locked --example publish '--' verify-mac $dir $Record.version
        } else {
            if ($Record.published -or $Record.macOnly) { throw '缺少原版 Mac 更新签名，请恢复签名存档' }
            Invoke-DockCargo run --locked --example publish '--' sign-mac $dir $Record.version
        }
        $signature = Get-Item -LiteralPath $file
        if ($signature.Length -ne 64 -or $signature.LinkType) { throw 'Mac ZIP 签名文件异常' }
        [pscustomobject]@{Name=$signature.Name;Path=$signature.FullName;Size=$signature.Length
            Digest='sha256:'+(Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()}
        if ($Record.macIndex) { Get-DockMacIndexAsset $Record $dir $Record.version }
    }
}
