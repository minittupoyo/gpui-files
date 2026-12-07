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
  Send-Keys '{TAB}'; Send-Keys '{DOWN}'; Send-Keys '{ENTER}'   # right pane: into mydir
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
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
