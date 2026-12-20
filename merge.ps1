#requires -Version 7.2
. "$PSScriptRoot/scripts/local.ps1"
Push-Location -LiteralPath $DockRoot
try { Merge-DockMain | Out-Null } finally { Pop-Location }
