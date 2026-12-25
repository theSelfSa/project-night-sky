# End-to-end check of a running Project Night Sky without the dial: simulated dial
# events (nightsky press / turn), Project Night Sky's own trace of what it did, and
# pictures of the island. Fake dial input acts on the window in front, so this
# opens a blank window of its own and stops if anything else comes to the front.
# It can't use Settings for that: with Settings in front the dial steers Settings.
#
#   pwsh -File tools\e2e.ps1 [-Out target\e2e] [-Media]
#
# -Media also focuses the player that is playing and tests seek and scrub on it.
param([string]$Out = (Join-Path $PSScriptRoot '..\target\e2e'), [switch]$Media)

$ErrorActionPreference = 'Stop'
$nightsky = Join-Path $PSScriptRoot '..\target\release\nightsky.exe'
New-Item -ItemType Directory -Force $Out | Out-Null
Get-ChildItem $Out -Filter *.png -ErrorAction SilentlyContinue | Remove-Item

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern short GetKeyState(int vk);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  public struct POINT { public int X; public int Y; }
}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr]-4)
$screenW = [W]::GetSystemMetrics(0)

$results = [System.Collections.Generic.List[object]]::new()
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    $results.Add([pscustomobject]@{ check = $name; ok = $ok; detail = $detail })
    $mark = if ($ok) { 'PASS' } else { 'FAIL' }
    Write-Host ("  {0}  {1}  {2}" -f $mark, $name, $detail) -ForegroundColor $(if ($ok) { 'Green' } else { 'Red' })
}

# --- Project Night Sky's trace ---
$pipeName = "nightsky-$((Get-Process -Id $PID).SessionId)"
$pipe = [System.IO.Pipes.NamedPipeClientStream]::new('.', $pipeName, 'InOut')
$pipe.Connect(2000)
$writer = [System.IO.StreamWriter]::new($pipe); $writer.AutoFlush = $true
$reader = [System.IO.StreamReader]::new($pipe)
$writer.WriteLine('{"op":"hello","client":"e2e"}')
$writer.WriteLine('{"op":"subscribe","topics":["trace"]}')
$pending = $null
function Drain([int]$ms) {
    $lines = @()
    $until = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $until) {
        if (-not $script:pending) { $script:pending = $reader.ReadLineAsync() }
        if ($script:pending.Wait(40)) {
            $lines += ($script:pending.Result | ConvertFrom-Json).text
            $script:pending = $null
        }
    }
    return $lines
}
function Has($lines, [string]$text) { [bool]($lines | Where-Object { $_ -like "*$text*" }) }

function Status {
    $p = [System.IO.Pipes.NamedPipeClientStream]::new('.', $pipeName, 'InOut')
    $p.Connect(2000)
    $w = [System.IO.StreamWriter]::new($p); $w.AutoFlush = $true
    $r = [System.IO.StreamReader]::new($p)
    $w.WriteLine('{"op":"hello","client":"e2e-status"}')
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $w.WriteLine('{"op":"status"}')
    $t = $r.ReadLineAsync()
    $ok = $t.Wait(2000)
    $ms = $sw.ElapsedMilliseconds
    $s = if ($ok) { $t.Result | ConvertFrom-Json } else { $null }
    $p.Dispose()
    return @{ status = $s; ms = $ms }
}

# The island strip of the screen, in real pixels.
function Shot([string]$name, [int]$height = 300) {
    $w = 1100
    $bmp = [System.Drawing.Bitmap]::new($w, $height)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen([int](($screenW - $w) / 2), 0, 0, 0, [System.Drawing.Size]::new($w, $height))
    $g.Dispose()
    $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

# The blank window everything here is pressed into.
$blank = Start-Process pwsh -PassThru -ArgumentList '-NoProfile', '-Command', @'
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form
$f.Text = 'Project Night Sky test window'; $f.Width = 320; $f.Height = 120; $f.StartPosition = 'CenterScreen'
$f.TopMost = $true; $f.Add_Shown({ $f.Activate() })
[void]$f.ShowDialog()
'@
$handle = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 250
    $blank.Refresh()
    if ($blank.MainWindowHandle -ne [IntPtr]::Zero -and $blank.MainWindowTitle -eq 'Project Night Sky test window') { $handle = $blank.MainWindowHandle; break }
}
function Close-Blank { if (-not $blank.HasExited) { Stop-Process -Id $blank.Id -Force -ErrorAction SilentlyContinue } }
function Front {
    if ($handle -eq [IntPtr]::Zero) { return $false }
    if ([W]::GetForegroundWindow() -ne $handle) { [void][W]::SetForegroundWindow($handle); Start-Sleep -Milliseconds 300 }
    return [W]::GetForegroundWindow() -eq $handle
}

# Stops rather than press into anything else.
function Run {
    if (-not (Front)) {
        Close-Blank
        Write-Host '  STOPPED: the test window is not in front, so nothing more was pressed.' -ForegroundColor Red
        exit 100
    }
    & $nightsky @args | Out-Null
}

Write-Host ''
Write-Host '  Project Night Sky end-to-end' -ForegroundColor White
$s = Status
Check 'running' ($null -ne $s.status) "answers in $($s.ms) ms"
Check 'dial connected' ([bool]$s.status.connected)

# 1. The knob is sound.
Drain 300 | Out-Null
# Down first, then up: at 100 an up turn would not come back down to where it was.
Run turn left 2
$t = Drain 500
Shot '01-volume' 160
Check 'knob turn = volume' (Has $t 'kind: Volume')
Run turn right 2
Drain 1600 | Out-Null

# 2. Knob click plays / pauses, and Project Night Sky keeps answering (it once froze here).
Run press knob_click
$t = Drain 1200
Shot '02-now-playing' 200
Check 'knob click = play / pause' (Has $t 'Play / pause')
$s = Status
Check 'still answering after the click' ($s.ms -lt 800) "$($s.ms) ms"
Run press knob_click
Drain 1500 | Out-Null
$s = Status
Check 'still answering after the second click' ($s.ms -lt 800) "$($s.ms) ms"

# 3. A held wheel released without turning does nothing.
Run press side_left_lower 700
$t = Drain 600
Check 'held wheel opens' (Has $t 'Wheel(WheelView')
Check 'released untouched: closes, runs nothing' ((Has $t 'WheelClosed') -and -not (Has $t 'Run('))

# 4. A tapped wheel stays open; turning moves the blob; the key closes it.
Run press side_left_lower 80
$t = Drain 400
Check 'tapped wheel stays open' (Has $t 'sticky: true')
Run turn right 2
Drain 350 | Out-Null
Shot '04-system-wheel' 520
Run press side_left_lower 80
$t = Drain 500
Check 'the key closes it' ((Has $t 'WheelClosed') -and -not (Has $t 'Run('))

# 5. Adjuster: the timer, in the Tools wheel. Left twice from nothing is Tools,
# and right seven from nothing is its seventh item.
Run press side_left_lower 80
Drain 250 | Out-Null
Run turn left 2
Run press knob_click
Drain 400 | Out-Null
Run turn right 7
Run press knob_click
$t = Drain 500
Check 'wheel item turns into an adjuster' (Has $t 'Adjusting')
Run turn right 2
Drain 300 | Out-Null
Shot '05-adjust' 160
Run turn left 6
Run press knob_click
$t = Drain 700
Check 'click ends the adjuster' (Has $t 'AdjustClosed')
Drain 1500 | Out-Null

# 6. Power opens a second wheel, and nothing in it is chosen here: Lock and Sleep
# act at once, so one lost notch on the way to Restart would be real. The engine's
# tests cover the second click that risky items ask for.
Run press side_left_lower 80
Drain 250 | Out-Null
Run turn left 1
Run press knob_click
$t = Drain 400
Shot '06-power' 520
Check 'Power opens a second wheel' (Has $t 'title: "Power"')
Run press side_left_lower 80
$t = Drain 500
Check 'the key closes it, nothing run' ((Has $t 'WheelClosed') -and -not (Has $t 'Run('))
Drain 800 | Out-Null

# 7. App wheel.
Run press side_right_lower 80
$t = Drain 400
Shot '07-app-wheel' 520
Check 'app wheel opens' (Has $t 'Wheel(WheelView')
Run press side_right_lower 80
Drain 600 | Out-Null

# 8. Island on its own: clipboard, Caps Lock, notice, dashboard.
# Only over text: a picture on the clipboard couldn't be put back.
$saved = Get-Clipboard -Raw -ErrorAction SilentlyContinue
if ($null -ne $saved) {
    Set-Clipboard -Value 'Project Night Sky clipboard preview'
    Start-Sleep -Milliseconds 500
    Shot '08-clipboard' 140
    Set-Clipboard -Value $saved
    Start-Sleep -Milliseconds 2200
}

if (-not (Front)) { Close-Blank; Write-Host '  STOPPED before Caps Lock: the test window is not in front.' -ForegroundColor Red; exit 100 }
$caps = [W]::GetKeyState(0x14) -band 1
[W]::keybd_event(0x14, 0x3A, 0, [UIntPtr]::Zero); [W]::keybd_event(0x14, 0x3A, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 450
Shot '08-caps' 140
[W]::keybd_event(0x14, 0x3A, 0, [UIntPtr]::Zero); [W]::keybd_event(0x14, 0x3A, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 300
Check 'Caps Lock back as it was' (([W]::GetKeyState(0x14) -band 1) -eq $caps)
Start-Sleep -Milliseconds 1600

Run notify 'Project Night Sky test' 'a notice from the command line'
Start-Sleep -Milliseconds 600
Shot '08-notice' 140
Start-Sleep -Milliseconds 3500

$p = New-Object W+POINT; [void][W]::GetCursorPos([ref]$p)
[void][W]::SetCursorPos([int]($screenW / 2), 0)
Start-Sleep -Milliseconds 1700
Shot '08-dashboard' 360
[void][W]::SetCursorPos($p.X, $p.Y)
Start-Sleep -Milliseconds 900
Shot '08-dashboard-closed' 360

# 9. Media in front (optional): seek and scrub through Windows media controls.
if ($Media) {
    $before = [W]::GetForegroundWindow()
    $player = Get-Process app, Spotify, AppleMusic, vlc, PotPlayerMini64 -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
    if ($player) {
        [void][W]::SetForegroundWindow($player.MainWindowHandle)
        Start-Sleep -Milliseconds 900
        Run press side_left_upper
        $t = Drain 500
        Check "back 10 s in $($player.ProcessName)" ((Has $t 'Back 10 s') -or (Has $t 'Back 5 s'))
        Run turn right 2 press
        $t = Drain 900
        Shot '09-scrub' 160
        Check 'press + turn = scrub' (Has $t 'kind: Scrub')
        # The dial reports a click when the knob is let go, and it does nothing.
        Run press knob_click
        $t = Drain 300
        Check 'letting go after press + turn does nothing' (-not $t)
        Run press side_right_upper
        Drain 500 | Out-Null
        [void][W]::SetForegroundWindow($before)
    } else {
        Check 'a player to test with' $false 'none open'
    }
}

# 10. Still healthy, once the wheels' graphics have been let go after two minutes.
Close-Blank
Start-Sleep -Seconds 130
$s = Status
# The biggest of the name: the two guards go by it too.
$proc = Get-Process nightskyd | Sort-Object PrivateMemorySize64 -Descending | Select-Object -First 1
Check 'answers at the end' ($s.ms -lt 800) "$($s.ms) ms"
Check 'threads' ($proc.Threads.Count -lt 40) "$($proc.Threads.Count)"
$mb = $proc.PrivateMemorySize64 / 1MB
Check 'memory' ($mb -lt 60) ('{0:N1} MB private' -f $mb)

$pipe.Dispose()
Close-Blank
$failed = @($results | Where-Object { -not $_.ok }).Count
Write-Host ''
Write-Host ("  {0} checks, {1} failed. Pictures in {2}" -f $results.Count, $failed, (Resolve-Path $Out)) -ForegroundColor White
$results | ConvertTo-Json | Set-Content (Join-Path $Out 'results.json')
exit $failed
