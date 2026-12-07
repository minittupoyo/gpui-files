# Start the app in a fresh sandbox, take one screenshot, close it. No keys are sent.
. "$PSScriptRoot\harness.ps1"
New-Fixture | Out-Null
try { Start-App; Save-Shot 'dry-run' | Out-Null; Complete-Test; Write-Host 'PASS' } catch { Stop-App; throw }
