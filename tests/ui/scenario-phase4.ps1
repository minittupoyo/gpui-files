# Phase 4 scenario: paste conflict prompt (replace / skip / keep both), context menu.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase4.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt') -Dirs @('mydir') | Out-Null
Set-Content -LiteralPath (Join-Path $script:Fixture 'alpha.txt') -Value 'new'
Set-Content -LiteralPath (Join-Path $script:Fixture 'mydir\alpha.txt') -Value 'old'
function Text([string]$Rel) { (Get-Content -LiteralPath (Join-Path $script:Fixture $Rel) -Raw).Trim() }
try {
  Start-App
  Send-Keys 'a'; Send-Keys '^c'               # copy alpha.txt (left pane)
  Send-Keys '{HOME}'; Send-Keys '{ENTER}'     # into mydir
  Send-Keys '^v'
  Save-Shot 'p4-1-conflict-prompt' | Out-Null
  Send-Keys 's' 600                           # skip
  if ((Text 'mydir\alpha.txt') -ne 'old') { Fail 'skip must keep the existing file' }
  Send-Keys '^v'; Send-Keys 'k'               # keep both
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'mydir\alpha (copy).txt') } 'keep both'
  if ((Text 'mydir\alpha.txt') -ne 'old') { Fail 'keep both must not touch the existing file' }
  Send-Keys '^v'; Send-Keys '{ESC}' 400       # cancel: nothing new
  if ((Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -ne 2) { Fail 'cancel must not copy' }
  Send-Keys '^v'; Send-Keys 'r'               # replace
  Wait-Until { (Text 'mydir\alpha.txt') -eq 'new' } 'replace'
  Save-Shot 'p4-2-after-replace' | Out-Null
  Send-Keys '%{LEFT}' 600                     # back to the root for the menu tests
  # ---- context menu (left pane, alpha.txt row) ----
  Mouse-RightClick 350 154
  Save-Shot 'p4-3-context-menu' | Out-Null
  Mouse-Click 385 302                          # Delete -> recycle bin
  Save-Shot 'p4-3b-after-delete-click' | Out-Null
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha.txt')) } 'menu delete'
  Send-Keys '^z' 1500
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha.txt') } 'undo menu delete'
  # blank-space menu: New folder, typed name, Enter
  Mouse-RightClick 400 450
  Save-Shot 'p4-4-blank-menu' | Out-Null
  Mouse-Click 420 468                          # first item: New folder
  Send-Keys 'FromMenu'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'FromMenu') } 'menu new folder'
  # Esc closes the menu without acting
  Mouse-RightClick 350 154
  Send-Keys '{ESC}'
  Save-Shot 'p4-5-menu-closed' | Out-Null
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
