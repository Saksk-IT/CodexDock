#requires -Version 7.2
param([string]$Path = (Join-Path $HOME 'CodexDock.dockkey'))
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw '密钥迁移需要 Windows' }
$full = [IO.Path]::GetFullPath($Path,(Get-Location).Path)
& "$PSScriptRoot/../dev.ps1" run --locked --example publish '--' export $full
if ($LASTEXITCODE) { throw '密钥导出失败' }
Write-Host "已保存 $full"
