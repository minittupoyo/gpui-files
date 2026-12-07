# Feature scenario (Explorer profile): bookmark list, drive list, bulk rename, refusing paths
# outside the sandbox. Run:
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-features.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture | Out-Null
try {
  Start-App
  Save-Shot 'feat-0-start' | Out-Null

  # Bookmark list and drive list open and close (the drive list is limited to the sandbox root).
  Send-Keys '^+b'; Save-Shot 'feat-1-bookmarks' | Out-Null; Send-Keys '{ESC}'
  Send-Keys '^+d'; Save-Shot 'feat-2-drives'    | Out-Null; Send-Keys '{ESC}'

  # Select alpha.txt + beta.md (Down x3, Shift+Down), bulk rename a=>Z via Ctrl+Shift+R.
  Send-Keys '{DOWN}{DOWN}{DOWN}'; Send-Keys '+{DOWN}'
  Send-Keys '^+r'; Send-Keys 'a'; Send-Keys '{END}'; Send-Keys 'Z'; Send-Keys '{ENTER}'
  Assert-FixtureFiles @('ZlphZ.txt','betZ.md','gamma.txt','mydir','new_sub')

  # F2 with several items selected opens the same bulk rename prompt; undo reverts both names.
  Send-Keys '^z' 800
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture 'alpha.txt') } 'undo bulk rename'
  Assert-FixtureFiles @('alpha.txt','beta.md','gamma.txt','mydir','new_sub')

  # A path outside the sandbox must be refused by the app's guard: clear the path box,
  # type the fixture's PARENT folder (a real, existing directory) and confirm.
  $parent = Split-Path -Parent $script:Fixture
  Send-Keys '^l'; Send-Keys '{END}'; Send-Keys '{BACKSPACE 200}'
  Send-Keys (ConvertTo-SendKeysText $parent); Send-Keys '{ENTER}'
  Save-Shot 'feat-3-outside-refused' | Out-Null   # expect: red "is outside the sandbox", still in the fixture
  Assert-FixtureFiles @('alpha.txt','beta.md','gamma.txt','mydir','new_sub')

  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
