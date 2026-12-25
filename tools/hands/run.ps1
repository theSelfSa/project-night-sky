# Live tests of the mouse and keyboard on a build from this repository. Swaps it in
# for the installed Project Night Sky, turns the mouse on in a copy of your settings for the
# run, and always puts everything back. Run it with nothing else going on: it uses
# real input, in a blank window of its own, and stops if that isn't in front.
#
#   pwsh -File tools\hands\run.ps1 [-Only keyboard]
param([int]$Limit = 45, [string[]]$Only = @('wheel', 'keyboard', 'mouse'))
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$dev = Join-Path $here '..\..\target\release'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $csc -nologo -target:winexe -platform:x64 -r:System.Windows.Forms.dll -r:System.Drawing.dll "-out:$here\recorder.exe" "$here\recorder.cs" | Where-Object { $_ -match 'error' }
function Gone { foreach ($i in 1..40) { if (-not (Get-Process nightskyd -ErrorAction SilentlyContinue)) { return }; Start-Sleep -Milliseconds 250 } }
$cfg = Join-Path $env:APPDATA 'Project Night Sky\nightsky.toml'
$keep = "$cfg.hands"
Copy-Item $cfg $keep -Force
$failed = 0
try {
    & "$dev\nightsky.exe" quit 2>&1 | Out-Null
    Gone
    Add-Content $cfg "`n[controls]`nmouse = true`n"
    Start-Process "$dev\nightskyd.exe" -WindowStyle Hidden
    Start-Sleep -Seconds 5
    foreach ($test in $Only) {
        Write-Host "== $test" -ForegroundColor Cyan
        $out = [IO.Path]::GetTempFileName()
        $p = Start-Process pwsh -ArgumentList '-NoProfile', '-File', "$here\$test.ps1" -RedirectStandardOutput $out -RedirectStandardError "$out.err" -NoNewWindow -PassThru
        if (-not $p.WaitForExit($Limit * 1000)) { Stop-Process -Id $p.Id -Force; Write-Host 'TIMED OUT' -ForegroundColor Red; $failed++ }
        Get-Content $out, "$out.err" -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_ -match '^FAIL|Exception') { $failed++ }
            if ($_ -match '^(PASS|FAIL|taken)|Exception|not in front') { $_.Substring(0, [math]::Min(96, $_.Length)) }
        }
        Remove-Item $out, "$out.err" -ErrorAction SilentlyContinue
    }
} finally {
    & "$dev\nightsky.exe" quit 2>&1 | Out-Null
    Gone
    Move-Item $keep $cfg -Force
    if (schtasks /query /tn Project Night Sky 2>$null) { schtasks /run /tn Project Night Sky 2>&1 | Out-Null }
    Remove-Item "$here\recorder.exe" -ErrorAction SilentlyContinue
}
Write-Host "$failed failed" -ForegroundColor $(if ($failed) { 'Red' } else { 'Green' })
exit $failed