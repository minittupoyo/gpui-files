# Phase 0 / Explorer-profile regression scenario. Run:
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase0.ps1
#
# Fixture: mydir\  new_sub\  alpha.txt  beta.md  gamma.txt   (folders sort first)
# Both panes start in the fixture; the left pane has the focus.
. "$PSScriptRoot\harness.ps1"

$root = @('alpha.txt','beta.md','gamma.txt','mydir','new_sub')

# ------------------------------------------------------------------ Explorer profile
New-Fixture | Out-Null
try {
  Start-App
  Save-Shot 'p0-0-start' | Out-Null

  # Selection: first Down selects row 0 (mydir); two more reach alpha.txt; Shift+Down adds beta.md.
  Send-Keys '{DOWN}{DOWN}{DOWN}'
  Send-Keys '+{DOWN}'
  Save-Shot 'p0-1-range-select' | Out-Null     # expect: alpha.txt + beta.md highlighted, "2 selected"

  # Ctrl+C, switch pane, open mydir there, Ctrl+V  => runs as a background job
  Send-Keys '^c'
  Send-Keys '{TAB}'
  Send-Keys '{DOWN}'; Send-Keys '{ENTER}'
  Send-Keys '^v' 200
  Wait-Until { (Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -eq 2 } 'paste to finish'
  Assert-DirFiles 'mydir' @('alpha.txt','beta.md')
  Assert-FixtureFiles $root                      # originals untouched
  Save-Shot 'p0-2-pasted' | Out-Null            # expect: right pane in mydir, both files selected

  # Ctrl+Z undoes the copy (the copies go to the recycle bin)
  Send-Keys '^z' 1200
  Wait-Until { (Get-ChildItem -LiteralPath (Join-Path $script:Fixture 'mydir')).Count -eq 0 } 'undo of copy'
  Assert-DirFiles 'mydir' @()

  # Backspace = Back (Explorer profile): right pane returns to the fixture root, Alt+Right goes forward again
  Send-Keys '{BACKSPACE}'
  Save-Shot 'p0-3-back' | Out-Null              # expect: right pane lists the 5 root items
  Send-Keys '%{RIGHT}'
  Save-Shot 'p0-4-forward' | Out-Null           # expect: right pane in mydir (empty)
  Send-Keys '%{LEFT}'

  # Delete -> recycle bin, Ctrl+Z restores. End selects the last row (gamma.txt).
  Send-Keys '{END}'
  Send-Keys '{DELETE}' 1200
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt')) } 'delete'
  Assert-FixtureFiles @('alpha.txt','beta.md','mydir','new_sub')
  Send-Keys '^z' 1500
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt') } 'restore from recycle bin'
  Assert-FixtureFiles $root

  # F2 rename: the cursor starts before the extension, so typing edits the stem.
  Send-Keys '{END}'
  Send-Keys '{F2}'; Send-Keys 'X'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'gammaX.txt') } 'rename'
  Send-Keys '^z' 800
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt') } 'undo rename'
  Assert-FixtureFiles $root

  # New folder (Ctrl+Shift+N) and undo
  Send-Keys '^+n'; Send-Keys 'nf'; Send-Keys '{ENTER}'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'nf') } 'new folder'
  Send-Keys '^z' 1200
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'nf')) } 'undo new folder'
  Assert-FixtureFiles $root

  # Shift+Delete asks for confirmation (n cancels), then deletes for good (y)
  Send-Keys '{END}'                              # gamma.txt
  Send-Keys '+{DELETE}'
  Save-Shot 'p0-5-confirm-permanent' | Out-Null  # expect: red-ish "PERMANENTLY delete" prompt
  Send-Keys 'n'
  Assert-FixtureFiles $root
  Send-Keys '+{DELETE}'; Send-Keys 'y' 1200
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'gamma.txt')) } 'permanent delete'
  Assert-FixtureFiles @('alpha.txt','beta.md','mydir','new_sub')

  # Live refresh: a file created from outside shows up without any key press.
  Set-Content -LiteralPath (Join-Path $script:Fixture 'external.txt') -Value 'x'
  Start-Sleep -Milliseconds 1200
  Save-Shot 'p0-6-watcher' | Out-Null           # expect: external.txt visible in both panes

  Complete-Test
} catch {
  Stop-App
  throw
}

# ------------------------------------------------------------------ Vim profile
New-Fixture | Out-Null
try {
  Start-App -Keymap 'vim'
  # j x3 => alpha.txt; c; Tab; p  => "alpha (copy).txt" appears next to it (both panes show the same folder)
  Send-Keys 'jjj'
  Send-Keys 'c'
  Send-Keys '{TAB}'
  Send-Keys 'p' 200
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha (copy).txt') } 'vim paste'
  Save-Shot 'p0-7-vim' | Out-Null
  Send-Keys 'u' 1200                             # u = undo
  Wait-Until { -not (Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha (copy).txt')) } 'vim undo'
  Assert-FixtureFiles $root

  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
