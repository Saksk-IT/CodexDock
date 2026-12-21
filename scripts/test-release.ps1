#requires -Version 7.2
. "$PSScriptRoot/release-github.ps1"

# Parse all entry points, including the production-only signing and verification paths.
foreach ($file in Get-ChildItem -Path "$PSScriptRoot/*.ps1","$DockRoot/*.ps1") {
    $errors = $null
    [Management.Automation.Language.Parser]::ParseFile($file.FullName,[ref]$null,[ref]$errors) | Out-Null
    if ($errors) { throw "$($file.Name) $($errors.Message)" }
}
$version = Get-DockVersion
if (!(Test-Path -LiteralPath "docs/releases/$version.md")) { throw "缺少 $version 发布说明" }

$desktop = '+++ b/src/macos/link.rs'
$sample = '+            br#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-' + 'offline-dock-fixture"}"#,'
Assert-DockAddedLines @($desktop, $sample)
foreach ($lines in @(
    @($desktop, $sample.Replace('offline', 'changed')),
    @($desktop, "$sample // extra data"),
    @($desktop, $sample, '+++ b/other.rs', $sample),
    @($desktop, $sample, ('+sk-' + ('x' * 20)))
)) {
    try {
        Assert-DockAddedLines $lines
        throw 'Did not reject a modified or unrelated test token'
    } catch {
        if ($_.Exception.Message -notlike '*疑似凭据*') { throw }
    }
}
Write-Host 'PASS exact offline desktop fixture and rejection of altered or unrelated tokens'

Assert-DockBuildPaths ([Text.Encoding]::ASCII.GetBytes('MZ /build/cargo/registry'))
foreach ($encoding in @([Text.Encoding]::UTF8,[Text.Encoding]::Unicode)) {
    $fixture = 'MZ ' + 'X:' + '\Users\Example\cargo\registry'
    try {
        Assert-DockBuildPaths ($encoding.GetBytes($fixture))
        throw 'Did not reject an embedded home directory'
    } catch {
        if ($_.Exception.Message -notlike '*个人目录*') { throw }
    }
}

# In-memory GitHub transport. Never sign, push or call GitHub in this test.
$expected = @(
    [pscustomobject]@{Name='package.exe';Path='package.exe';Digest='sha256:aaa';Size=4}
    [pscustomobject]@{Name='latest.json';Path='latest.json';Digest='sha256:bbb';Size=3}
)
$draft = [pscustomobject]@{id=42;draft=$true;tag_name='v1.0.0';assets=@()}
$uploads = [Collections.Generic.List[string]]::new()
function Invoke-DockApi([string]$Path,[string]$Method='GET',[string]$File) {
    if ($Path -eq 'releases/42' -and $Method -eq 'GET') { return $draft }
    if ($Path -ne 'releases/42/assets' -or $Method -ne 'POST') { throw "Unexpected API $Path" }
    $uploads.Add($File)
    if ($uploads.Count -eq 2) { throw 'interrupted before upload' }
    $item = $expected | Where-Object Path -eq $File
    $draft.assets += [pscustomobject]@{name=$item.Name;state='uploaded';digest=$item.Digest;size=$item.Size}
    if ($uploads.Count -eq 1) { throw 'interrupted after upload' }
}
function Assert-DockStopped([string]$Reason) {
    try { Send-DockAssets $draft $expected | Out-Null } catch {
        if ($_.Exception.Message -like "*$Reason*") { return }
        throw
    }
    throw "Expected error $Reason"
}
Assert-DockStopped 'interrupted before upload'
if ($draft.assets.Count -ne 1) { throw 'missing first asset' }
Send-DockAssets $draft $expected | Out-Null
Send-DockAssets $draft $expected | Out-Null
if (($uploads -join ',') -ne 'package.exe,latest.json,latest.json') { throw 'duplicated asset' }
$draft.assets[0].digest='sha256:bad'
Assert-DockStopped '附件异常'
$draft.assets[0].digest=$expected[0].Digest
$draft.assets[0].size=1
Assert-DockStopped '附件异常'
$draft.assets[0].size=4
$macAsset=[pscustomobject]@{name='CodexDock-macos-arm64-1.0.0.dmg';size=100;state='uploaded';digest=('sha256:'+('a'*64))}
$mixed=[pscustomobject]@{tag_name='v1.0.0';draft=$false;assets=@($draft.assets)+@($macAsset)}
Assert-DockAssets $mixed $expected
foreach ($bad in 'CodexDock-macos-arm64-1.0.1.dmg','other.zip','CodexDock-macos-arm64-1.0.0.zip.exe') {
    $macAsset.name=$bad
    try { Assert-DockAssets $mixed $expected; throw 'unexpected other asset' }
    catch { if($_.Exception.Message -notlike '附件异常*') { throw } }
}
Write-Host 'PASS separate version-bound Mac downloads and Windows feed'
$folder = Join-Path $DockRoot "target/test-mac-assets-$([guid]::NewGuid().ToString('N'))"
$source = Join-Path $folder 'fixture'
$zip = Join-Path $folder 'artifact.zip'
$out = Join-Path $folder 'unpacked'
[IO.Directory]::CreateDirectory($source) | Out-Null
foreach ($suffix in 'zip','dmg','zip.sha256','dmg.sha256') {
    [IO.File]::WriteAllText((Join-Path $source "CodexDock-macos-arm64-1.0.0.$suffix"), 'fixture')
}
[IO.Compression.ZipFile]::CreateFromDirectory($source,$zip)
$digest = "sha256:$((Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant())"
try { Expand-DockMacBuild $zip $out '1.0.0' ('sha256:' + ('b'*64)); throw 'accepted invalid digest' }
catch { if ($_.Exception.Message -notmatch '归档摘要不符') { throw } }
try { Expand-DockMacBuild $zip $out '1.0.1' $digest; throw 'accepted wrong Mac version' }
catch { if ($_.Exception.Message -notmatch '归档缺少') { throw } }
Expand-DockMacBuild $zip $out '1.0.0' $digest
if (@(Get-ChildItem -LiteralPath $out -File).Count -ne 4) { throw 'incomplete Mac package' }
Write-Host 'PASS Mac artifact provenance checks and exact four-file extraction'
function New-DockMacFixture([string]$Path,[int]$Cpu,[string]$Public) {
    [IO.Directory]::CreateDirectory($Path) | Out-Null
    $prefix = Join-Path $Path 'CodexDock-macos-arm64-1.0.0'
    $disk = [byte[]]::new(1024)
    [Text.Encoding]::ASCII.GetBytes('koly').CopyTo($disk,512)
    [IO.File]::WriteAllBytes("$prefix.dmg",$disk)
    $app = [IO.Compression.ZipFile]::Open("$prefix.zip",'Create')
    try {
        if ($Public) {
            $writer = [IO.StreamWriter]::new($app.CreateEntry('CodexDock.app/Contents/Resources/update.pub').Open())
            try { $writer.Write($Public) } finally { $writer.Dispose() }
        }
        foreach ($entry in 'MacOS/CodexDock','Helpers/codexdock') {
            $writer = [IO.BinaryWriter]::new($app.CreateEntry("CodexDock.app/Contents/$entry").Open())
            try {
                $writer.Write([uint32]4277009103)
                $writer.Write($Cpu)
                $writer.Write([byte[]]::new(24))
            } finally { $writer.Dispose() }
        }
    } finally { $app.Dispose() }
    foreach ($ext in 'dmg','zip') {
        $file = "$prefix.$ext"
        $sum = (Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText("$file.sha256","$sum  $(Split-Path $file -Leaf)")
    }
}
New-DockMacFixture "$folder/intel" 16777223
try { Get-DockMacAssets "$folder/intel" '1.0.0' | Out-Null; throw 'accepted Intel' }
catch { if ($_.Exception.Message -notmatch '架构不符') { throw } }
New-DockMacFixture "$folder/arm" 16777228
if (@(Get-DockMacAssets "$folder/arm" '1.0.0').Count -ne 4) { throw 'rejected arm64' }
try { Get-DockMacAssets "$folder/arm" '1.0.0' -RequireKey | Out-Null; throw 'accepted missing key' }
catch { if ($_.Exception.Message -notmatch '缺少 Mac 更新公钥') { throw } }
New-DockMacFixture "$folder/wrong-key" 16777228 'mismatched'
try { Get-DockMacAssets "$folder/wrong-key" '1.0.0' -RequireKey | Out-Null; throw 'accepted wrong key' }
catch { if ($_.Exception.Message -notmatch 'Mac 更新公钥不匹配') { throw } }
New-DockMacFixture "$folder/key" 16777228 (Get-Content -LiteralPath "$DockRoot/assets/update.pub" -Raw)
& {
    function Get-DockMacBuild { return "$folder/key" }
    $calls = [Collections.Generic.List[string]]::new()
    function Invoke-DockCargo {
        $calls.Add($args[5])
        if ($args[5] -eq 'sign-mac') {
            [IO.File]::WriteAllBytes((Join-Path $args[6] "CodexDock-macos-arm64-$($args[7]).zip.sig"), [byte[]]::new(64))
        }
    }
    $receipt = [pscustomobject]@{version='1.0.0';commit=('a'*40);macSigned=$true}
    $first = @(Get-DockReleaseMacAssets $receipt)
    $second = @(Get-DockReleaseMacAssets $receipt)
    if ($first.Count -ne 5 -or $second.Count -ne 5 -or $first[4].Size -ne 64 -or
        ($first.Digest -join ',') -ne ($second.Digest -join ',') -or ($calls -join ',') -ne 'sign-mac,verify-mac') {
        throw 'Mac signature not created once and reused'
    }
    function Get-DockMacBuild { throw 'unexpected GitHub build request' }
    $receipt | Add-Member macOnly $true
    $receipt | Add-Member local $true
    $localFiles = @(Get-DockReleaseMacAssets $receipt -LocalDirectory "$folder/key")
    if (($localFiles.Digest -join ',') -ne ($first.Digest -join ',')) { throw 'Mac local assets changed' }
    $receipt.macDigests = 'different'
    try { Get-DockReleaseMacAssets $receipt -LocalDirectory "$folder/key"; throw 'accepted changed Mac package' }
    catch { if ($_.Exception.Message -notmatch '文件已变化') { throw } }
}
Write-Host 'PASS Mac updater public key and signed asset retry'
& {
    $calls = [Collections.Generic.List[string]]::new()
    $receipt = [pscustomobject]@{version='1.0.0';macOnly=$true;macIndex=$true;macDigests=$null}
    $receipt.macDigests = ((Get-DockMacAssets "$folder/key" '1.0.0' -RequireKey).Digest -join ',')
    function Invoke-DockCargo {
        $calls.Add($args[5])
        if ($args[5] -eq 'mac-index') {
            [IO.File]::WriteAllText((Join-Path $args[6] 'latest-macos-arm64.json'), '{"version":"1.0.0"}')
        }
    }
    $files = @(Get-DockReleaseMacAssets $receipt -LocalDirectory "$folder/key")
    if ($files.Count -ne 6 -or $files[5].Name -cne 'latest-macos-arm64.json' -or
        $receipt.macIndexDigest -cne $files[5].Digest -or ($calls -join ',') -ne 'verify-mac,mac-index') {
        throw 'missing signed Mac pointer'
    }
    $prior = [pscustomobject]@{previous='1.0.2';windowsOnly=$true}
    $remote = @{content='{"version":"1.0.0"}'}
    function Invoke-WebRequest {
        param($Uri,$OutFile,$MaximumRedirection,$TimeoutSec,$ErrorAction)
        if ($Uri -cne 'https://github.com/Saksk-IT/CodexDock/releases/download/v1.0.2/latest-macos-arm64.json') {
            throw 'unexpected feed request'
        }
        [IO.File]::WriteAllText($OutFile,$remote.content)
    }
    $old = Get-DockPreviousMacIndex $prior
    if ($old.Digest -cne $files[5].Digest -or $calls[-1] -ne 'verify-mac-index') { throw 'Mac feed changed' }
    $remote.content = '{"version":"1.0.1"}'
    try { Get-DockPreviousMacIndex $prior; throw 'accepted different Mac feed on retry' }
    catch { if ($_.Exception.Message -notmatch '清单已变化') { throw } }
    $remote.content = '{"version":"1.0.3"}'
    try { Get-DockPreviousMacIndex $prior; throw 'accepted future Mac version' }
    catch { if ($_.Exception.Message -notmatch '清单无效') { throw } }
}
Write-Host 'PASS versioned Mac feed, Windows-only carry across releases and retry pinning'
[IO.File]::AppendAllText("$folder/arm/CodexDock-macos-arm64-1.0.0.dmg",'changed')
try { Get-DockMacAssets "$folder/arm" '1.0.0' | Out-Null; throw 'accepted mismatched DMG' }
catch { if ($_.Exception.Message -notmatch '摘要不符') { throw } }
Write-Host 'PASS arm64 binaries, disk image and SHA-256 sidecars'
$draft.assets[0].state='starter'
Assert-DockStopped '附件异常'
$draft.assets=@()
$draft.draft=$false
Assert-DockStopped '草稿状态已改变'
Write-Host 'PASS release retry, digest, size, incomplete uploads and immutable published files'

# Simulate a successful publish with a lost HTTP response, then retry a public release.
$server = @{release=$null;created=0;published=0;uploaded=0;ready=$false;interrupted=$false}
$testRecord = [pscustomobject]@{
    version='1.0.0';commit=('a'*40);previous='0.8.0';pushed=$false;published=$false;macSigned=$true
}
function Assert-DockOrigin {}
function Sync-DockCommit {}
function Get-DockTag { $testRecord.commit }
function Get-DockRelease { $server.release }
function Get-DockAssets { $expected[0..1] }
function Get-DockReleaseMacAssets {
    if (!$server.ready) { throw 'no Mac package' }
    $fixtures[2..6]
}
function Save-DockReceipt {}
function Invoke-DockGit { 'Release notes' }
$fixtures = @($expected) + @(foreach ($ext in 'dmg.sha256','dmg','zip.sha256','zip','zip.sig') {
    $name = "CodexDock-macos-arm64-1.0.0.$ext"
    [pscustomobject]@{Name=$name;Path=$name;Size=12;Digest=('sha256:'+('b'*64))}
})
function Invoke-DockApi([string]$Path,[string]$Method='GET',$Data,[string]$File,[switch]$AllowMissing) {
    switch ("$Method $Path") {
        'GET releases/latest' { return @{tag_name='v0.9.0'} }
        'POST releases' {
            $server.created++
            $server.release = [pscustomobject]@{id=4;draft=$true;assets=@();tag_name=$Data.tag_name;target_commitish=$Data.target_commitish}
            return $server.release
        }
        'GET releases/4' { return $server.release }
        'POST releases/4/assets' {
            if (!$server.interrupted -and $server.uploaded -eq 4) {
                $server.interrupted = $true
                throw 'interrupted during Mac upload'
            }
            $server.uploaded++
            $asset = $fixtures | Where-Object Path -ceq $File
            $server.release.assets += @{name=$asset.Name;state='uploaded';size=$asset.Size;digest=$asset.Digest}
        }
        'PATCH releases/4' {
            if ($server.release.assets.Count -ne $fixtures.Count) { throw 'incomplete public release' }
            $server.published++
            $server.release.draft = $false
            throw 'lost response'
        }
        default { throw "unexpected request $Method $Path" }
    }
}
try { Publish-DockGitHub 'fixture' $testRecord; throw 'accepted missing Mac' }
catch { if ($_.Exception.Message -ne 'no Mac package') { throw } }
if (!$testRecord.pushed -or $server.published -or $server.created) { throw 'missing build published a release' }
$server.ready = $true
try { Publish-DockGitHub 'fixture' $testRecord; throw 'ignored partial upload' }
catch { if ($_.Exception.Message -ne 'interrupted during Mac upload') { throw } }
if (!$server.release.draft -or $server.published -or $server.release.assets.Count -ne 4) { throw 'partial upload was published' }
Publish-DockGitHub 'fixture' $testRecord
Publish-DockGitHub 'fixture' $testRecord
if (!$testRecord.pushed -or !$testRecord.published -or $testRecord.previous -ne '0.9.0' -or
    $server.created -ne 1 -or $server.published -ne 1 -or $server.uploaded -ne 7) {
    throw 'Retry recreated a published release'
}
Write-Host 'PASS dual-platform draft, Mac interruption, previous version discovery and lost response retry'

& {
    $server = @{release=$null;created=0;published=0;uploaded=0;interrupted=$true}
    $pointer = [pscustomobject]@{Name='latest-macos-arm64.json';Path='latest-macos-arm64.json';Size=90;Digest=('sha256:'+('c'*64))}
    $fixtures = @($fixtures[1..6]) + @($pointer)
    $testRecord = [pscustomobject]@{version='1.0.0';commit=('a'*40);previous='0.9.0';local=$true
        pushed=$false;published=$false;macOnly=$true;macSigned=$true;macIndex=$true}
    try { Publish-DockGitHub 'fixture' $testRecord; throw 'accepted missing skip marker' }
    catch { if ($_.Exception.Message -notmatch '跳过 CI') { throw } }
    function Get-DockMacOnlyAssets { $fixtures }
    function Get-DockReleaseMacAssets { throw 'attempted remote archive' }
    Publish-DockGitHub 'fixture' $testRecord
    Publish-DockGitHub 'fixture' $testRecord
    if (!$testRecord.published -or $server.published -ne 1 -or $server.uploaded -ne 7 -or
        $server.release.assets.name -cnotcontains 'latest-macos-arm64.json' -or
        $server.release.assets.name -cnotcontains 'latest.json' -or ($server.release.assets.name -like '*.exe')) {
        throw 'incorrect Mac-only publication'
    }
}
Write-Host 'PASS local Mac-only retry, skip marker, Mac pointer and unchanged Windows index'

& {
    $server = @{release=$null;created=0;published=0;uploaded=0;interrupted=$true}
    $pointer = [pscustomobject]@{Name='latest-macos-arm64.json';Path='latest-macos-arm64.json';Size=90;Digest=('sha256:'+('c'*64))}
    $fixtures = @($expected[0..1]) + @($pointer)
    function Get-DockPreviousMacIndex { $pointer }
    $testRecord = [pscustomobject]@{version='1.0.0';commit=('a'*40);previous='0.9.0';local=$true
        pushed=$false;published=$false;windowsOnly=$true;dualPlatform=$false;macSigned=$false;macIndex=$true}
    function Get-DockReleaseMacAssets { throw 'attempted remote archive' }
    try { Publish-DockGitHub 'fixture' $testRecord; throw 'accepted missing Windows-only marker' }
    catch { if ($_.Exception.Message -notmatch '匹配的版本提交') { throw } }
    function Invoke-DockGit { 'Release notes'; '[windows-only]'; '[skip ci]' }
    Publish-DockGitHub 'fixture' $testRecord
    Publish-DockGitHub 'fixture' $testRecord
    if (!$testRecord.published -or $server.published -ne 1 -or $server.uploaded -ne 3 -or
        $server.release.assets.name -cnotcontains 'latest-macos-arm64.json' -or
        $server.release.assets.name -cnotcontains 'latest.json' -or !($server.release.assets.name -like '*.exe')) {
        throw 'incorrect Windows-only publication'
    }
}
Write-Host 'PASS Windows-only retry, release marker, EXE and both signed indexes'
