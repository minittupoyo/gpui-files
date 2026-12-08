# Recursive search scenario: Ctrl+Shift+F, results picker, Enter jumps to the hit.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-search.ps1
. "$PSScriptRoot\harness.ps1"

New-Fixture -Files @('alpha.txt') -Dirs @('mydir') | Out-Null
$deep = Join-Path $script:Fixture 'mydir\inner'
New-Item -ItemType Directory -Path $deep | Out-Null
Set-Content -LiteralPath (Join-Path $deep 'needle_zzz.txt') -Value 'x'
Set-Content -LiteralPath (Join-Path $script:Fixture 'mydir\other.txt') -Value 'x'
try {
  Start-App
  Send-Keys '^+f'; Send-Keys 'NEEDLE'; Send-Keys '{ENTER}' 1500
  Save-Shot 'search-1-results' | Out-Null
  Send-Keys '{ENTER}' 600                     # jump to the hit
  Save-Shot 'search-2-jumped' | Out-Null
  Send-Keys '{F2}'; Send-Keys 'X'; Send-Keys '{ENTER}'   # proves the hit is selected, in its own folder
  Wait-Until { Test-Path -LiteralPath (Join-Path $deep 'needle_zzzX.txt') } 'rename of the hit'
  Complete-Test
  Write-Host 'PASS'
} catch {
  Stop-App
  throw
}
