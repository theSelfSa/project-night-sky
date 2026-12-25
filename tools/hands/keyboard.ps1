# Live test of keyboard control on a dev build, in a blank window of my own. Real
# injected keys, each preceded by a focus check. The only item picked is Tools,
# which opens another wheel; everything else is cancelled with Esc.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class K {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; public uint a, b; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public KI ki; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  static INPUT I(ushort vk, bool up) { return new INPUT { type = 1, ki = new KI { vk = vk, flags = up ? 2u : 0u } }; }
  public static uint Chord(ushort[] held, ushort key) {
    var l = new System.Collections.Generic.List<INPUT>();
    foreach (var h in held) l.Add(I(h, false));
    l.Add(I(key, false)); l.Add(I(key, true));
    for (int i = held.Length - 1; i >= 0; i--) l.Add(I(held[i], true));
    return SendInput((uint)l.Count, l.ToArray(), Marshal.SizeOf(typeof(INPUT)));
  }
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
function Front { [K]::GetForegroundWindow() -eq $h }
function Guard { foreach ($i in 1..10) { if (Front) { return }; [void][K]::SetForegroundWindow($h); Start-Sleep -Milliseconds 200 }; throw 'the test window is not in front' }
$sid = (Get-Process -Id $PID).SessionId
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$sid", 'InOut'); $pipe.Connect(2000)
$w0 = [IO.StreamWriter]::new($pipe); $w0.AutoFlush = $true; $r = [IO.StreamReader]::new($pipe)
$w0.WriteLine('{"op":"hello","client":"keytest"}'); $w0.WriteLine('{"op":"subscribe","topics":["trace"]}')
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
$ctrl = 0x11; $alt = 0x12; $shift = 0x10
function Key([ushort]$vk) { Guard; [void][K]::Chord([ushort[]]@(), $vk) }
function Short([ushort]$vk) { Guard; [void][K]::Chord([ushort[]]@($ctrl, $alt, $shift), $vk) }
function Index($t) { if (($t | Select-Object -Last 1) -match 'index: (\w+(\(\d+\))?)') { $Matches[1] } }
function Title($t) { if (($t | Select-Object -Last 1) -match 'title: "(\w+)"') { $Matches[1] } }
$status = { & "$PSScriptRoot\..\..\target\release\nightsky.exe" status | Out-String | ConvertFrom-Json }
try {
    [void](Drain 200)
    "taken: " + (((& $status).shortcuts_taken) -join ', ')

    Short 0x20; $t = Drain 500
    Report 'Ctrl+Alt+Shift+Space opens the System wheel' ((Title $t) -eq 'System') (Title $t)
    Key 0x27; $t = Drain 250
    Report 'Right moves the highlight' ((Index $t) -eq 'Some(0)') (Index $t)
    Key 0x28; $t = Drain 250
    Report 'Down moves it on' ((Index $t) -eq 'Some(1)') (Index $t)
    Key 0x25; $t = Drain 250
    Report 'Left moves it back' ((Index $t) -eq 'Some(0)') (Index $t)
    Key 0x1B; $t = Drain 300
    Report 'Esc closes it' ([bool]($t -like '*WheelClosed*')) ''
    Report 'and nothing ran' (-not ($t -like '*Run(*')) ''
    Report 'focus stayed' (Front)

    Short 0x41; $t = Drain 500
    Report 'Ctrl+Alt+Shift+A opens the App wheel' ([bool](Title $t)) (Title $t)
    Key 0x1B; [void](Drain 300)

    Short 0x4B; $t = Drain 500
    Report 'Ctrl+Alt+Shift+K opens the Keys wheel' ((Title $t) -eq 'Keys') (Title $t)
    Key 0x1B; [void](Drain 300)

    # Enter picks what's highlighted: Tools, the eighth, which opens another wheel.
    Short 0x20; [void](Drain 400)
    foreach ($i in 1..8) { Key 0x27; [void](Drain 60) }
    $t = Drain 200
    $ok = $true
    Short 0x20; $t = Drain 300   # the same shortcut closes it
    Report 'the same shortcut closes it' ([bool]($t -like '*WheelClosed*')) ''
    Short 0x20; [void](Drain 400)
    foreach ($i in 1..8) { Key 0x27; $t = Drain 80; $last = Index $t }
    if ($last -eq 'Some(7)') {
        Key 0x0D; $t = Drain 500
        Report 'Enter picks it' ([bool]($t -like '*title: "Tools"*')) ((@($t) -replace '^(.{0,34}).*', '$1') -join ' | ')
    } else { Report 'got to Tools' $false $last }
    Key 0x1B; [void](Drain 300)
    Report 'focus stayed to the end' (Front)
} finally {
    try { Guard; [void][K]::Chord([ushort[]]@(), 0x1B) } catch {}
    if (-not $blank.HasExited) { Stop-Process -Id $blank.Id -Force -ErrorAction SilentlyContinue }
}
