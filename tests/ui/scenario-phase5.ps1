# Phase 5 scenario: drag and drop (onto a folder row, onto the other pane, Ctrl = copy, onto the tree).
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase5.ps1
# Fixture rows in the left pane (y): mydir 126, other 154, alpha 182, beta 210, delta 238, gamma 266.
# Tree rows (x~60): root 71, mydir 93, other 115.  Right pane x ~ 900.
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt','beta.md','delta.txt','gamma.txt') -Dirs @('mydir','other') | Out-Null
try {
  Start-App
  Mouse-Drag 350 182 350 126                  # alpha -> mydir (same pane, folder row)
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'mydir\alpha.txt') } 'drop on folder row'
  Mouse-Drag 350 182 900 154                  # beta -> 'other' shown in the right pane
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'other\beta.md') } 'drop on other pane row'
  Mouse-Drag 350 210 350 154 -Ctrl            # gamma, Ctrl = copy -> other
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'other\gamma.txt') } 'ctrl-drop copies'
  Mouse-Drag 350 182 60 115                   # delta -> tree node 'other'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'other\delta.txt') } 'drop on tree'
  Save-Shot 'p5-1-after-drops' | Out-Null
  Assert-DirFiles '' @('gamma.txt','mydir','other')
  Assert-DirFiles 'mydir' @('alpha.txt')
  Assert-DirFiles 'other' @('beta.md','delta.txt','gamma.txt')
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
