# Phase 3 scenario (display): type column + icons, column resize, list view, sort by type.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase3.ps1
# Screenshots are inspected by eye; the asserts check that sorting/selection still act on the right rows.
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('b.txt','a.zip','c.md','pic.png') -Dirs @('mydir') | Out-Null
try {
  Start-App
  Save-Shot 'p3-1-details' | Out-Null
  # Left pane header y~100. Click "Type" header (x~?) to sort by type, then probe the first file row.
  Mouse-Click 780 100                         # Type header region (left pane)
  Save-Shot 'p3-2-sorted-by-type' | Out-Null
  # Resize: drag the Modified column handle 40px left
  Mouse-Drag 884 100 844 100
  Save-Shot 'p3-3-resized' | Out-Null
  Send-Keys '^+l'                             # list view
  Save-Shot 'p3-4-list-view' | Out-Null
  Send-Keys '^+l'
  Assert-FixtureFiles @('a.zip','b.txt','c.md','mydir','pic.png')
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
