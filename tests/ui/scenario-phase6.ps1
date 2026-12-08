# Phase 6 scenario: Japanese text goes through the IME input handler (typed as Unicode characters;
# a real composition window cannot be driven from SendKeys).
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase6.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt') | Out-Null
$jp = (@(0x65E5,0x672C,0x8A9E) | ForEach-Object { [char]$_ }) -join ''   # nihongo
try {
  Start-App
  Send-Keys 'a'                               # select alpha.txt by type-ahead
  Send-Keys '{F2}'; Send-Keys '{HOME}'
  Send-Keys (ConvertTo-SendKeysText ($jp + '_'))
  Save-Shot 'p6-1-japanese-typed' | Out-Null
  Send-Keys '{ENTER}'
  $expect = $jp + '_alpha.txt'
  Wait-Until { Test-Path -LiteralPath (Join-Path $script:Fixture $expect) } 'japanese rename'
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
