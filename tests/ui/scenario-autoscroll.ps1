# Auto-scroll scenario: hold a file drag near the bottom edge of a long list; the list must scroll.
#   powershell -ExecutionPolicy Bypass -File tests\ui\scenario-autoscroll.ps1
. "$PSScriptRoot\harness.ps1"

$names = 1..80 | ForEach-Object { 'file{0:D2}.txt' -f $_ }
New-Fixture -Files $names -Dirs @() | Out-Null
try {
  Start-App
  Save-Shot 'as-1-top' | Out-Null
  Move-MouseTo 290 140                         # first row of the left pane
  [W]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
  foreach ($y in 200,300,400,500,570) { Move-MouseTo 290 $y; Start-Sleep -Milliseconds 40 }
  Start-Sleep -Milliseconds 1500                # hold near the bottom edge: should scroll down
  Save-Shot 'as-2-held-bottom' | Out-Null
  foreach ($y in 400,300,200,140) { Move-MouseTo 290 $y; Start-Sleep -Milliseconds 40 }
  Start-Sleep -Milliseconds 100
  Move-MouseTo 290 128                          # top zone: scrolls back up
  Start-Sleep -Milliseconds 2500
  Save-Shot 'as-3-held-top' | Out-Null
  Move-MouseTo 900 300   # outside the list rows, same folder: no-op
  [W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400   # drop on the other pane (same folder: no-op)
  Assert-FixtureFiles $names
  Complete-Test
  Write-Host 'PASS'
} catch {
  [W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  Stop-App
  throw
}
