# UI test harness for gpui-files. Dot-source from a scenario:  . "$PSScriptRoot\harness.ps1"
#
# Safety layers (any failure aborts the run and kills the app):
#   1. The app is always started with `--sandbox <fresh fixture dir>`; the app itself refuses to
#      touch anything outside that folder, and disables opening files, bookmarks and session saving.
#   2. Keys are only sent while the app window is the foreground window (SendKeys goes to whatever
#      has focus, so this also protects other programs).
#   3. Before/after fingerprints of the places a mistake could land (home, Desktop, Documents,
#      Downloads, Videos, the app's settings) must be identical, otherwise the run fails.
#
# Env: GPUI_FILES_EXE overrides the binary (default: target\debug\gpui-files.exe).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public struct RECT { public int L,T,R,B; }
}
"@
# Physical pixels everywhere, so window coordinates match the screenshots.
[W]::SetProcessDPIAware() | Out-Null

$script:Root    = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$script:Exe     = if ($env:GPUI_FILES_EXE) { $env:GPUI_FILES_EXE } else { Join-Path $script:Root 'target\debug\gpui-files.exe' }
$script:OutDir  = Join-Path $env:TEMP 'gpui-files-ui-test'
$script:App     = $null
$script:Handle  = [IntPtr]::Zero
$script:Fixture = $null
$script:Before  = $null

function Get-ExternalFingerprint {
  # Names only for big shared folders (so unrelated activity such as a log file doesn't matter much);
  # full content for the app's own settings.
  $home_ = $env:USERPROFILE
  $parts = @()
  $parts += 'HOME: ' + ((Get-ChildItem -LiteralPath $home_ -Force -ErrorAction SilentlyContinue |
      Where-Object { $_.Name -notmatch '^\.|^NTUSER|^ntuser' } | Sort-Object Name | ForEach-Object Name) -join '|')
  foreach ($d in 'Desktop','Documents','Downloads','Videos') {
    $p = Join-Path $home_ $d
    $parts += "$d`: " + ((Get-ChildItem -LiteralPath $p -Force -ErrorAction SilentlyContinue |
        Sort-Object Name | ForEach-Object { "$($_.Name):$($_.Length)" }) -join '|')
  }
  $cfg = Join-Path $env:APPDATA 'gpui-files'
  foreach ($f in 'bookmarks.txt','session.txt') {
    $p = Join-Path $cfg $f
    $parts += "$f`: " + $(if (Test-Path -LiteralPath $p) { [IO.File]::ReadAllText($p) } else { 'absent' })
  }
  return $parts
}

function Stop-App {
  if ($script:App -and -not $script:App.HasExited) { Stop-Process -Id $script:App.Id -Force }
}

function Fail($msg) {
  Stop-App
  throw "UI TEST FAILED: $msg"
}

function New-Fixture([string[]]$Files = @('alpha.txt','beta.md','gamma.txt'), [string[]]$Dirs = @('mydir','new_sub')) {
  $dir = Join-Path $script:OutDir ([guid]::NewGuid().ToString('N').Substring(0,8))
  New-Item -ItemType Directory -Path $dir | Out-Null
  foreach ($d in $Dirs)  { New-Item -ItemType Directory -Path (Join-Path $dir $d) | Out-Null }
  foreach ($f in $Files) { Set-Content -LiteralPath (Join-Path $dir $f) -Value 'hi' }
  $script:Fixture = (Resolve-Path -LiteralPath $dir).Path
  return $script:Fixture
}

function Start-App([string]$Keymap = '') {
  if (-not (Test-Path -LiteralPath $script:Exe)) { Fail "binary not found: $script:Exe (run cargo build)" }
  if (-not $script:Fixture) { Fail 'call New-Fixture before Start-App' }
  # Refuse to run if the fixture is not under TEMP (belt and braces; the app also confines itself).
  if (-not $script:Fixture.StartsWith($env:TEMP, [StringComparison]::OrdinalIgnoreCase)) { Fail "fixture outside TEMP: $script:Fixture" }
  $script:Before = Get-ExternalFingerprint
  # The key profile comes from an env var so the user's real settings never matter in tests.
  if ($Keymap) { $env:GPUI_FILES_KEYMAP = $Keymap } else { Remove-Item Env:\GPUI_FILES_KEYMAP -ErrorAction SilentlyContinue }
  $script:App = Start-Process -FilePath $script:Exe -ArgumentList '--sandbox', "`"$script:Fixture`"" -PassThru
  Remove-Item Env:\GPUI_FILES_KEYMAP -ErrorAction SilentlyContinue
  Start-Sleep 3
  $script:App.Refresh()
  if ($script:App.HasExited) { Fail "app exited immediately (exit code $($script:App.ExitCode))" }
  $script:Handle = $script:App.MainWindowHandle
  if ($script:Handle -eq [IntPtr]::Zero) { Fail 'app has no main window' }
  [W]::SetForegroundWindow($script:Handle) | Out-Null
  Start-Sleep -Milliseconds 800
}

function Assert-Focus {
  if ($script:App.HasExited) { Fail 'app is no longer running' }
  if ([W]::GetForegroundWindow() -ne $script:Handle) { Fail 'app window lost focus; refusing to send keys' }
}

function Send-Keys([string]$Keys, [int]$Wait = 400) {
  Assert-Focus
  [Windows.Forms.SendKeys]::SendWait($Keys)
  Start-Sleep -Milliseconds $Wait
}

function ConvertTo-SendKeysText([string]$Text) {
  # SendKeys treats + ^ % ~ ( ) { } [ ] specially; wrap each in braces to type it literally.
  return [regex]::Replace($Text, '[+^%~(){}\[\]]', { param($m) '{' + $m.Value + '}' })
}

# ---- mouse (always inside the app window; the real cursor moves, so don't touch the mouse meanwhile)
$script:VK_CONTROL = 0x11; $script:VK_SHIFT = 0x10
function Move-MouseTo([int]$X, [int]$Y) {
  Assert-Focus
  $r = New-Object W+RECT; [W]::GetWindowRect($script:Handle, [ref]$r) | Out-Null
  if ($X -lt 0 -or $Y -lt 0 -or $X -ge ($r.R - $r.L) -or $Y -ge ($r.B - $r.T)) { Fail "mouse target ($X,$Y) is outside the app window" }
  [W]::SetCursorPos($r.L + $X, $r.T + $Y) | Out-Null
  Start-Sleep -Milliseconds 80
}
function Hold-Modifiers([switch]$Ctrl, [switch]$Shift, [bool]$Down) {
  $flag = if ($Down) { 0 } else { 2 }
  if ($Ctrl)  { [W]::keybd_event($script:VK_CONTROL, 0, $flag, [UIntPtr]::Zero) }
  if ($Shift) { [W]::keybd_event($script:VK_SHIFT, 0, $flag, [UIntPtr]::Zero) }
}
function Mouse-Click([int]$X, [int]$Y, [switch]$Ctrl, [switch]$Shift, [int]$Count = 1) {
  Move-MouseTo $X $Y
  Hold-Modifiers -Ctrl:$Ctrl -Shift:$Shift -Down $true
  for ($i = 0; $i -lt $Count; $i++) {
    [W]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40   # left down
    [W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80   # left up
  }
  Hold-Modifiers -Ctrl:$Ctrl -Shift:$Shift -Down $false
  Start-Sleep -Milliseconds 300
}
function Mouse-RightClick([int]$X, [int]$Y) {
  Move-MouseTo $X $Y
  [W]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40   # right down
  [W]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 300  # right up
}
function Mouse-Drag([int]$X1, [int]$Y1, [int]$X2, [int]$Y2, [switch]$Ctrl) {
  Move-MouseTo $X1 $Y1
  Hold-Modifiers -Ctrl:$Ctrl -Down $true
  [W]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
  $steps = 8
  for ($i = 1; $i -le $steps; $i++) {
    Move-MouseTo ([int]($X1 + ($X2 - $X1) * $i / $steps)) ([int]($Y1 + ($Y2 - $Y1) * $i / $steps))
    Start-Sleep -Milliseconds 40
  }
  Start-Sleep -Milliseconds 100
  [W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  Hold-Modifiers -Ctrl:$Ctrl -Down $false
  Start-Sleep -Milliseconds 300
}

function Save-Shot([string]$Name) {
  Assert-Focus
  New-Item -ItemType Directory -Force -Path $script:OutDir | Out-Null
  $r = New-Object W+RECT
  [W]::GetWindowRect($script:Handle, [ref]$r) | Out-Null
  $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  [Drawing.Graphics]::FromImage($bmp).CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  $path = Join-Path $script:OutDir "$Name.png"
  $bmp.Save($path)
  Write-Host "screenshot: $path"
  return $path
}

function Assert-DirFiles([string]$Rel, [string[]]$Expected) {
  $dir = if ($Rel) { Join-Path $script:Fixture $Rel } else { $script:Fixture }
  $actual = @(Get-ChildItem -LiteralPath $dir -Force | Sort-Object Name | ForEach-Object Name)
  $want = @($Expected | Sort-Object)
  if (Compare-Object $actual $want) { Fail "contents of '$Rel' differ.`n  expected: $($want -join ', ')`n  actual:   $($actual -join ', ')" }
  Write-Host "ok: '$Rel' = $($want -join ', ')"
}

function Wait-Until([scriptblock]$Condition, [string]$What, [int]$TimeoutSec = 8) {
  $end = (Get-Date).AddSeconds($TimeoutSec)
  while ((Get-Date) -lt $end) {
    if (& $Condition) { return }
    Start-Sleep -Milliseconds 200
  }
  Fail "timed out waiting for: $What"
}

function Assert-FixtureFiles([string[]]$Expected) {
  $actual = (Get-ChildItem -LiteralPath $script:Fixture -Force | Sort-Object Name | ForEach-Object Name)
  $want = $Expected | Sort-Object
  if (Compare-Object $actual $want) { Fail "fixture contents differ.`n  expected: $($want -join ', ')`n  actual:   $($actual -join ', ')" }
  Write-Host "ok: fixture contains $($want -join ', ')"
}

function Complete-Test {
  # Close the window normally, then make sure nothing outside the fixture changed.
  if ($script:App -and -not $script:App.HasExited) {
    $script:App.CloseMainWindow() | Out-Null
    if (-not $script:App.WaitForExit(3000)) { Stop-App }
  }
  $after = Get-ExternalFingerprint
  $diff = Compare-Object $script:Before $after
  if ($diff) { throw "UI TEST FAILED: state outside the sandbox changed:`n$($diff | Out-String)" }
  Write-Host 'ok: nothing outside the sandbox changed'
  Remove-Item -LiteralPath $script:Fixture -Recurse -Force
}
