# Phase 2 scenario (navigation): back/forward/up buttons and breadcrumb bar.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase2.ps1
# The folder tree (210px) is open by default, so the left pane starts at x~219.
# Left pane nav buttons (window coords): back x~240, forward x~268, up x~296, y~76.
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt') -Dirs @('mydir') | Out-Null
function Make-Folder([string]$Name) {
  Send-Keys '^+n'; Send-Keys $Name; Send-Keys '{ENTER}'
}
try {
  Start-App
  Send-Keys '{DOWN}'; Send-Keys '{ENTER}'            # into mydir
  Save-Shot 'p2-1-in-mydir' | Out-Null
  Mouse-Click 240 76                                   # back button -> fixture root
  Make-Folder 'AtRoot'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'AtRoot') } 'back button'
  Mouse-Click 268 76                                   # forward button -> mydir
  Make-Folder 'InMydir'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'mydir\InMydir') } 'forward button'
  Mouse-Click 296 76                                   # up button -> fixture root
  Make-Folder 'AfterUp'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'AfterUp') } 'up button'
  Save-Shot 'p2-2-after-up' | Out-Null
  # Clicking a breadcrumb that leads outside the sandbox must be refused: stay in the fixture.
  Mouse-Click 470 71                                  # 'gpui-files-ui-test' segment
  Make-Folder 'StillHere'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'StillHere') } 'sandbox refused breadcrumb'
  Save-Shot 'p2-3-breadcrumb-refused' | Out-Null
  # Folder tree: the root is expanded, click its first child (AfterUp, sorted) to enter it.
  Save-Shot 'p2-4a-before-tree' | Out-Null
  Mouse-Click 70 93
  Make-Folder 'ViaTree'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'AfterUp\ViaTree') } 'tree click'
  Save-Shot 'p2-4-tree' | Out-Null
  Assert-FixtureFiles @('AfterUp','StillHere','AtRoot','alpha.txt','mydir')
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
