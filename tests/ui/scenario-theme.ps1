# Theme scenario: Ctrl+Shift+T switches dark <-> light (settings are not saved in the sandbox).
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-theme.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture | Out-Null
try {
  Start-App
  Send-Keys '{DOWN}{DOWN}{DOWN}'; Send-Keys '+{DOWN}'
  Save-Shot 'theme-1-dark' | Out-Null
  Send-Keys '^+t'
  Mouse-RightClick 350 154
  Save-Shot 'theme-2-light-menu' | Out-Null
  Send-Keys '{ESC}'
  Send-Keys '^+t'
  Save-Shot 'theme-3-back-to-dark' | Out-Null
  Assert-FixtureFiles @('alpha.txt','beta.md','gamma.txt','mydir','new_sub')
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
