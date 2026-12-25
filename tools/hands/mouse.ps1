# Live test of mouse buttons on a dev build, in a blank window of my own. The test
# window records what really reaches it. No wheel is ever let go with an item
# highlighted: it's closed first through the local channel.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class M {
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public MI mi; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  public static void Mouse(uint flags, uint data) { var i = new INPUT { type = 0, mi = new MI { flags = flags, data = data } }; SendInput(1, new[] { i }, Marshal.SizeOf(typeof(INPUT))); }
}
'@
$seen = (Join-Path ([IO.Path]::GetTempPath()) 'nightsky-hands-seen.txt'); Remove-Item $seen -ErrorAction SilentlyContinue
$launch = "Add-Type -AssemblyName System.Windows.Forms; [void][Reflection.Assembly]::LoadFrom('$PSScriptRoot\recorder.exe'); `$f = [Rec]::new('$seen'); [void]`$f.ShowDialog()"
$blank = Start-Process pwsh -PassThru -ArgumentList '-NoProfile', '-Command', $launch
$h = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 250
    $h = [M]::FindWindowW([NullString]::Value, 'Project Night Sky test window')
    if ($h -ne [IntPtr]::Zero) { break }
}
if ($h -eq [IntPtr]::Zero) { throw 'no test window' }
Start-Sleep -Milliseconds 500
function Front { [M]::GetForegroundWindow() -eq $h }
function Guard { if (-not (Front)) { [void][M]::SetForegroundWindow($h); Start-Sleep -Milliseconds 200 }; if (-not (Front)) { throw 'the test window is not in front' } }
$sid = (Get-Process -Id $PID).SessionId
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$sid", 'InOut'); $pipe.Connect(2000)
$w0 = [IO.StreamWriter]::new($pipe); $w0.AutoFlush = $true; $r = [IO.StreamReader]::new($pipe)
$w0.WriteLine('{"op":"hello","client":"mousetest"}'); $w0.WriteLine('{"op":"subscribe","topics":["trace"]}')
$send = [IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$sid", 'InOut'); $send.Connect(2000)
$w = [IO.StreamWriter]::new($send); $w.AutoFlush = $true; $w.WriteLine('{"op":"hello","client":"mousetest-send"}')
$script:pending = $null
function Drain([int]$ms) {
    $out = @(); $until = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $until) {
        if (-not $script:pending) { $script:pending = $r.ReadLineAsync() }
        if ($script:pending.Wait(20)) { $t = ($script:pending.Result | ConvertFrom-Json).text; if ($t) { $out += $t }; $script:pending = $null }
    }
    $out
}
function Report([string]$name, [bool]$ok, [string]$more = '') { '{0}  {1}  {2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $more }
function Seen { $x = (Get-Content $seen -Raw -ErrorAction SilentlyContinue); Remove-Item $seen -ErrorAction SilentlyContinue; (($x -split "`n") | Where-Object { $_ }) -join ',' }
$XD = 0x0080; $XU = 0x0100
$home0 = New-Object M+POINT; [void][M]::GetCursorPos([ref]$home0)
$box = New-Object M+RECT; [void][M]::GetWindowRect($h, [ref]$box)
$cx = [int](($box.L + $box.R) / 2); $cy = [int](($box.T + $box.B) / 2)
try {
    Guard; [void][M]::SetCursorPos($cx, $cy); Start-Sleep -Milliseconds 150
    [void](Drain 200); [void](Seen)

    # A tap reaches the window as an ordinary Back, a little later.
    Guard; [M]::Mouse($XD, 1); Start-Sleep -Milliseconds 50; [M]::Mouse($XU, 1)
    $t = Drain 350
    $s = Seen
    Report 'a tap is still Back' ($s -eq 'xdown,xup,back') $s
    Report 'and opens no wheel' (-not ($t -like '*Wheel(*')) ''

    # A hold opens the wheel, and the window sees no click.
    Guard; [M]::Mouse($XD, 1); $t = Drain 500
    Report 'a hold opens the System wheel' ([bool]($t -like '*title: "System"*')) ''
    Report 'the button was swallowed' ((Seen) -eq '') ''
    Report 'focus stayed' (Front)
    # A flick, then the wheel is closed before the button comes up.
    Guard; [void][M]::SetCursorPos($cx + 120, $cy); $t = Drain 250
    Report 'a flick lands on an item' ([bool](($t | Select-Object -Last 1) -match 'index: Some')) ''
    $w.WriteLine('{"op":"wheel_pointer","what":2}'); $t = Drain 300
    Report 'closed from here, nothing ran' (-not ($t -like '*Run(*')) ''
    Guard; [M]::Mouse($XU, 1); $t = Drain 300
    Report 'letting go afterwards does nothing' (-not ($t -like '*Run(*') -and (Seen) -eq '') ''
    Guard; [void][M]::SetCursorPos($cx, $cy); Start-Sleep -Milliseconds 700

    # Held and scrolled at once, it's the knob: no wheel, no click. (Volume is put back.)
    $before = $null
    Guard; [M]::Mouse($XD, 1); Start-Sleep -Milliseconds 40
    [M]::Mouse(0x0800, 120); $t = Drain 120
    [M]::Mouse(0x0800, [uint32](4294967296 - 120)); $t += Drain 300
    Guard; [M]::Mouse($XU, 1); $t += Drain 300
    Report 'hold and scroll turns the knob' ([bool]($t -like '*volume*' -or $t -like '*Volume*')) ''
    Report 'no wheel opened' (-not ($t -like '*Wheel(*')) ''
    Report 'no click came through' ((Seen) -eq '') ''

    # The other button still does its own thing when it's only tapped.
    Guard; [M]::Mouse($XD, 2); Start-Sleep -Milliseconds 40; [M]::Mouse($XU, 2); [void](Drain 350)
    Report 'the forward tap goes through' ((Seen) -like 'xdown,xup*') ''

    # With nothing held, the wheel is the app's.
    Guard; [M]::Mouse(0x0800, 120); $t = Drain 200
    Report 'plain scrolling is left alone' (-not ($t -like '*olume*')) ''
    Report 'focus stayed to the end' (Front)
} finally {
    try { $w.WriteLine('{"op":"wheel_pointer","what":2}') } catch {}
    [void][M]::SetCursorPos($home0.X, $home0.Y)
    if (-not $blank.HasExited) { Stop-Process -Id $blank.Id -Force -ErrorAction SilentlyContinue }
}
