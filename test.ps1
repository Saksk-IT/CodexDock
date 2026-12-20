#requires -Version 7.2
. "$PSScriptRoot/scripts/local.ps1"
Push-Location -LiteralPath $DockRoot
try {
    Invoke-DockGit diff --check HEAD
    foreach ($suite in 'test-workflow','test-release') {
        $output = & (Join-Path $PSHOME 'pwsh') -NoProfile -NonInteractive -File "$DockRoot/scripts/$suite.ps1" 2>&1
        if ($LASTEXITCODE) { $output | Out-Host; throw "脚本测试失败 $suite" }
        $output | Where-Object { $_ -like 'PASS *' } | Out-Host
    }
    Invoke-DockCargo fmt --all --check
    Invoke-DockCargo clippy --locked --all-targets '--' '-D' warnings
    Invoke-DockCargo test --locked --all-targets
    Invoke-DockCargo build --locked
    Write-Host '本机测试通过'
} finally { Pop-Location }
