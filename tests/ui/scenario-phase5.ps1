# Phase 5 scenario: drag and drop (onto a folder row, Ctrl = copy, onto the tree, onto a tab).
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase5.ps1
# Fixture rows (y): mydir 126, other 154, alpha 182, beta 210, delta 238, gamma 266.
# Tree rows (x~60): root 71, mydir 93, other 115.  With two tabs everything shifts down 26px.
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt','beta.md','delta.txt','gamma.txt') -Dirs @('mydir','other') | Out-Null
try {
  Start-App
  Mouse-Drag 350 182 350 126                  # alpha -> mydir (folder row)
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'mydir\alpha.txt') } 'drop on folder row'
  Mouse-Drag 350 238 350 154 -Ctrl            # gamma, Ctrl = copy -> other   (rows: mydir other beta delta gamma)
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'other\gamma.txt') } 'ctrl-drop copies'
  Mouse-Drag 350 210 60 115                   # delta -> tree node 'other'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'other\delta.txt') } 'drop on tree'
  # tab drop: open tab 2, go into mydir, drag alpha onto tab 1 => it lands in the fixture root
  Send-Keys '^t' 400
  Mouse-Click 350 154 -Count 2                # mydir (rows shifted by the tab strip: mydir 152)
  Mouse-Drag 350 152 40 68
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha.txt') } 'drop on tab'
  Save-Shot 'p5-1-after-drops' | Out-Null
  Assert-DirFiles '' @('alpha.txt','beta.md','gamma.txt','mydir','other')
  Assert-DirFiles 'mydir' @()
  Assert-DirFiles 'other' @('delta.txt','gamma.txt')
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
