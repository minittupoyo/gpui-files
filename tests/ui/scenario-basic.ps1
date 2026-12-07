# Basic regression scenario: lists, bulk rename, copy between panes. Run:
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-basic.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture | Out-Null
try {
  Start-App
  Save-Shot 'basic-0-start' | Out-Null

  # Bookmarks list and drives list open and close (drives list is limited to the sandbox root here).
  Send-Keys '+b'; Save-Shot 'basic-1-bookmarks' | Out-Null; Send-Keys '{ESC}'
  Send-Keys '^d'; Save-Shot 'basic-2-drives'    | Out-Null; Send-Keys '{ESC}'

  # Mark alpha.txt and beta.md, bulk rename a=>Z.
  Send-Keys '{DOWN}{DOWN}'; Send-Keys ' '; Send-Keys ' '
  Send-Keys '+r'; Send-Keys 'a'; Send-Keys '{END}'; Send-Keys 'Z'; Send-Keys '{ENTER}'
  Assert-FixtureFiles @('ZlphZ.txt','betZ.md','gamma.txt','mydir','new_sub')

  # Navigating outside the sandbox must be refused by the app's guard: clear the path box,
  # type the fixture's PARENT folder (a real, existing directory) and confirm.
  $parent = Split-Path -Parent $script:Fixture
  Send-Keys '^l'; Send-Keys '{END}'; Send-Keys '{BACKSPACE 200}'
  Send-Keys (ConvertTo-SendKeysText $parent); Send-Keys '{ENTER}'
  Save-Shot 'basic-3-outside-refused' | Out-Null   # expect: red "is outside the sandbox", still in fixture
  Assert-FixtureFiles @('ZlphZ.txt','betZ.md','gamma.txt','mydir','new_sub')

  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
