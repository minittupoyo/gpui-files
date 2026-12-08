# Tabs scenario: Ctrl+T opens a tab at the same folders, Ctrl+W closes it, tab strip clicks switch.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-tabs.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt') -Dirs @('mydir') | Out-Null
try {
  Start-App
  Send-Keys '^t'                              # tab 2 (same folders)
  Send-Keys '{DOWN}'; Send-Keys '{ENTER}'     # tab 2: left pane into mydir
  Save-Shot 'tabs-1-two-tabs' | Out-Null
  # In tab 2 the left pane is in mydir: a new folder lands there, not in the fixture root.
  Send-Keys '^+n'; Send-Keys 'InTab2'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'mydir\InTab2') } 'folder made in tab 2'
  Mouse-Click 40 68                           # first tab in the strip
  Send-Keys '^+n'; Send-Keys 'InTab1'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'InTab1') } 'folder made in tab 1 (still at root)'
  Send-Keys '^w'                              # close tab 1; tab 2 remains
  Save-Shot 'tabs-2-closed' | Out-Null
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
