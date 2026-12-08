# Phase 1 scenario (Explorer profile): type-ahead, mouse selection, rubber band, blank-click.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase1.ps1
#
# Fixture: mydir\  alpha.txt  apple.txt  beta.md  gamma.txt
# Row centres in a pane (window coordinates): mydir 136, alpha 164, apple 192, beta 220, gamma 248.
# The folder tree takes x 8..218. Left pane x ~ 230..650, right pane x ~ 680..1100; blank list area below y ~ 270.
. "$PSScriptRoot\harness.ps1"

$files = @('alpha.txt','apple.txt','beta.md','gamma.txt')
New-Fixture -Files $files -Dirs @('mydir') | Out-Null
$all = $files + @('mydir')
function Rename-Probe([string]$Expect) {
  # F2, type X before the extension, Enter -> proves which row was selected. Then undo.
  Send-Keys '{F2}'; Send-Keys 'X'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture $Expect) } "rename to $Expect"
  Send-Keys '^z' 800
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture $Expect)) } "undo rename of $Expect"
  Assert-FixtureFiles $all
}

try {
  Start-App

  # ---- type-ahead --------------------------------------------------------------------
  Send-Keys 'a'                 # first match from an empty selection: alpha.txt
  Send-Keys 'a'                 # same letter again, quickly: cycles to apple.txt
  Rename-Probe 'appleX.txt'
  Start-Sleep -Milliseconds 1300
  Send-Keys 'g'                 # new prefix after a pause: gamma.txt
  Rename-Probe 'gammaX.txt'
  Start-Sleep -Milliseconds 1300
  Send-Keys 'be'                # two letters = prefix "be": beta.md
  Rename-Probe 'betaX.md'
  Send-Keys '{ESC}'

  # ---- mouse: click, Ctrl-click, Shift-click ------------------------------------------
  Mouse-Click 350 164                         # alpha
  Mouse-Click 350 220 -Ctrl                   # + beta
  Mouse-Click 350 248 -Shift                  # range from the Ctrl-clicked anchor (beta) to gamma
  Save-Shot 'p1-1-mouse-select' | Out-Null    # expect: beta.md + gamma.txt selected, "2 selected"
  # copy the selection into mydir through the right pane to see exactly what was selected
  Send-Keys '^c'
  Mouse-Click 350 128 -Count 2                # double-click mydir: enter it
  Send-Keys '^v' 200
  Wait-Until { (Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -eq 2 } 'paste'
  Assert-DirFiles 'mydir' @('beta.md','gamma.txt')
  Send-Keys '^z' 1200
  Wait-Until { (Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -eq 0 } 'undo paste'
  Send-Keys '%{LEFT}' 600                     # back to the fixture root

  # ---- rubber band from blank space ----------------------------------------------------
  # press below the last row, drag up to the middle of apple.txt => apple, beta, gamma
  Mouse-Drag 400 450 400 192
  Save-Shot 'p1-2-rubber-band' | Out-Null     # expect: apple/beta/gamma selected, "3 selected"
  Send-Keys '^c'
  Mouse-Click 350 128 -Count 2                # into mydir
  Send-Keys '^v' 200
  Wait-Until { (Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -eq 3 } 'paste 2'
  Assert-DirFiles 'mydir' @('apple.txt','beta.md','gamma.txt')
  Send-Keys '%{LEFT}' 600

  # ---- rubber band that starts on the blank part of a row (right of the name) ------------------
  Mouse-Drag 600 164 600 248                  # alpha .. gamma rows, pressed at x=600 (no name there)
  Save-Shot 'p1-2b-band-from-row-blank' | Out-Null
  Send-Keys '{DELETE}' 1200                   # trash the 4 selected files, proving what was selected
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt')) } 'band from row blank selected gamma'
  Assert-FixtureFiles @('mydir')
  Send-Keys '^z' 1500
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt') } 'undo trash'
  Assert-FixtureFiles $all

  # ---- blank click clears the selection --------------------------------------------------
  Mouse-Click 400 164                         # select alpha in the left pane
  Mouse-Click 400 450                         # click blank space
  Save-Shot 'p1-3-blank-click' | Out-Null     # expect: nothing selected
  Send-Keys '{DELETE}' 600                    # with nothing selected Delete must do nothing
  Assert-DirFiles '' $all

  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
