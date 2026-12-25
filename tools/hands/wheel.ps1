# Live test of pointer wheels on a dev build, in a blank window of my own. Every
# injected event is preceded by a check that the blank window is in front, and the
# only item picked is one that just opens another wheel.

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class T {
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public MI mi; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder b, int n);
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  public static string Under() { POINT p; GetCursorPos(out p); var b = new System.Text.StringBuilder(64); GetClassNameW(WindowFromPoint(p), b, 64); return b.ToString(); }
  public static void Mouse(uint flags, uint data) { var i = new INPUT { type = 0, mi = new MI { flags = flags, data = data } }; SendInput(1, new[] { i }, Marshal.SizeOf(typeof(INPUT))); }
}
'@
$blank = Start-Process pwsh -PassThru -ArgumentList '-NoProfile', '-Command', @'
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form
$f.Text = 'Project Night Sky test window'; $f.Width = 360; $f.Height = 140; $f.StartPosition = 'CenterScreen'
$f.TopMost = $true; $f.Add_Shown({ $f.Activate() })
[void]$f.ShowDialog()
'@
$h = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 250
    $blank.Refresh()
    if ($blank.MainWindowHandle -ne [IntPtr]::Zero -and $blank.MainWindowTitle -eq 'Project Night Sky test window') { $h = $blank.MainWindowHandle; break }
}
Start-Sleep -Milliseconds 400
function Front { [T]::GetForegroundWindow() -eq $h }
function Guard { if (-not (Front)) { [void][T]::SetForegroundWindow($h); Start-Sleep -Milliseconds 200 }; if (-not (Front)) { throw 'the test window is not in front' } }

$sid = (Get-Process -Id $PID).SessionId
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$sid", 'InOut'); $pipe.Connect(2000)
$w0 = [IO.StreamWriter]::new($pipe); $w0.AutoFlush = $true; $r = [IO.StreamReader]::new($pipe)
$send = [IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$sid", 'InOut'); $send.Connect(2000)
$w = [IO.StreamWriter]::new($send); $w.AutoFlush = $true; $w.WriteLine('{"op":"hello","client":"aimtest-send"}')
$w0.WriteLine('{"op":"hello","client":"aimtest"}'); $w0.WriteLine('{"op":"subscribe","topics":["trace"]}')
$script:pending = $null
function Drain([int]$ms) {
    $out = @(); $until = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $until) {
        if (-not $script:pending) { $script:pending = $r.ReadLineAsync() }
        if ($script:pending.Wait(20)) { $t = ($script:pending.Result | ConvertFrom-Json).text; if ($t) { $out += $t }; $script:pending = $null }
    }
    $out
}
function Sim([string]$control, [bool]$down) {
    Guard
    $w.WriteLine((@{ op = 'simulate'; control = $control; pressed = $down; hand = 'mouse' } | ConvertTo-Json -Compress))
}
function Report([string]$name, [bool]$ok, [string]$more = '') { '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $more }
$home0 = New-Object T+POINT; [void][T]::GetCursorPos([ref]$home0)
$box = New-Object T+RECT; [void][T]::GetWindowRect($h, [ref]$box)
$cx = [int](($box.L + $box.R) / 2); $cy = [int](($box.T + $box.B) / 2)
try {
    [void](Drain 200)
    Guard; [void][T]::SetCursorPos($cx, $cy); Start-Sleep -Milliseconds 80

    # Opens, and takes the pointer.
    Sim 'side_left_lower' $true
    $t = Drain 500
    Report 'mouse hand opens the wheel' ([bool]($t -like '*Wheel(*')) ($t | Select-Object -First 1 | ForEach-Object { $_.Substring(0, [math]::Min(150, $_.Length)) })
    Report 'the wheel window takes the pointer' ([T]::Under() -eq 'NightSky-wheel') ([T]::Under())
    Report 'focus stayed' (Front)

    # A flick right moves the highlight, with no key pressed.
    Guard; [void][T]::SetCursorPos($cx + 120, $cy); $t = Drain 300
    $one = ($t | Select-Object -Last 1)
    Report 'a flick moves the highlight' ([bool]($one -match 'index: Some\((\d+)\)')) ($(if ($one -match 'index: \w+(\(\d+\))?') { $Matches[0] }))
    Guard; [void][T]::SetCursorPos($cx, $cy + 120); $t = Drain 300
    $two = ($t | Select-Object -Last 1)
    Report 'another direction, another item' ([bool]($two -and $two -ne $one)) ($(if ($two -match 'index: \w+(\(\d+\))?') { $Matches[0] }))

    # Real mouse wheel over the wheel's window: a notch.
    Guard; [T]::Mouse(0x0800, [uint32](4294967296 - 120)); $t = Drain 300
    Report 'scrolling moves it too' ([bool]($t -like '*Wheel(*')) ($(if (($t | Select-Object -Last 1) -match 'index: \w+(\(\d+\))?') { $Matches[0] }))

    # Right click swaps wheels, and the key-up that follows doesn't close it.
    Guard; [T]::Mouse(0x0008, 0); [T]::Mouse(0x0010, 0); $t = Drain 400
    Report 'right click swaps wheels' ([bool]($t -like '*Wheel(*')) (($t | Select-Object -Last 1) -replace '^(.{0,110}).*', '$1')
    # Middle button puts it away, running nothing. Only then does the key come up.
    Guard; [T]::Mouse(0x0020, 0); [T]::Mouse(0x0040, 0); $t = Drain 400
    Report 'middle click cancels' ([bool]($t -like '*WheelClosed*')) ''
    Report 'nothing ran' (-not ($t -like '*Run(*')) ''
    $closed = [bool]($t -like '*WheelClosed*')
    if (-not $closed) { $w.WriteLine('{"op":"wheel_pointer","what":2}'); [void](Drain 300) }
    Sim 'side_left_lower' $false
    $t = Drain 300
    Report 'letting go afterwards runs nothing' (-not ($t -like '*Run(*')) ''

    # A left click runs what's highlighted: Tools, which only opens another wheel.
    Guard; [void][T]::SetCursorPos($cx, $cy); Start-Sleep -Milliseconds 60
    Sim 'side_left_lower' $true
    $t = Drain 400
    'after opening: ' + (@($t) -replace '^(.{0,60}).*', '$1' -join ' | ')
    Guard; $step = [math]::PI * 2 / 10; $a = -[math]::PI / 2 + 8 * $step
    [void][T]::SetCursorPos($cx + [int](150 * [math]::Cos($a)), $cy + [int](150 * [math]::Sin($a)))
    $t = Drain 300
    $on = ($t | Select-Object -Last 1) -match 'index: Some\(7\)'
    Report 'aimed at Tools' $on ("lines {0}; last: {1}" -f @($t).Count, (($t | Select-Object -Last 1) -replace '.*(title: "w+").*(index: w+((d+))?).*', '$1 $2'))
    if ($on) {
        Guard; [T]::Mouse(0x0002, 0); [T]::Mouse(0x0004, 0); $t = Drain 500
        Report 'left click picks it' ([bool]($t -like '*title: "Tools"*')) ''
        Report 'focus stayed through the click' (Front)
    }
    $w.WriteLine('{"op":"wheel_pointer","what":2}'); [void](Drain 300)
    Sim 'side_left_lower' $false
    $t = Drain 300
    Report 'and it closes clean' (-not ($t -like '*Run(*')) ''
    Start-Sleep -Milliseconds 700
    Report 'clicks go through again' ([T]::Under() -notlike 'NightSky-wheel') ([T]::Under())
    Report 'focus stayed to the end' (Front)
} finally {
    try { $w.WriteLine('{"op":"wheel_pointer","what":2}') } catch {}
    [void][T]::SetCursorPos($home0.X, $home0.Y)
    if (-not $blank.HasExited) { Stop-Process -Id $blank.Id -Force -ErrorAction SilentlyContinue }
}
