#requires -Version 7.2
. "$PSScriptRoot/scripts/local.ps1"
Push-Location -LiteralPath $DockRoot
try {
    Invoke-DockGit diff --check HEAD
    & "$DockRoot/scripts/test-workflow.ps1" 6>$null
    & "$DockRoot/scripts/test-release.ps1" 6>$null
    Write-Host '离线仓库、发布与重试演练通过'
    Invoke-DockCargo fmt --all --check
    Invoke-DockCargo clippy --locked --all-targets '--' '-D' warnings
    Invoke-DockCargo test --locked
    if ($IsWindows) { Invoke-DockCargo test --locked --example publish }
    Invoke-DockCargo build --locked
    Write-Host '本机测试通过'
} finally { Pop-Location }
