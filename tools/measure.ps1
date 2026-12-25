# What the running Project Night Sky costs: memory, threads, handles and CPU, at idle and
# with its heavier overlays up. Reads the process and opens only Project Night Sky's own
# windows, so it's safe with anything in front.
#
#   pwsh -File tools\measure.ps1 [-Seconds 15] [-Wheel] [-Out target\measure.json]
#
# -Wheel also holds the System wheel open. That's a simulated key, so have a
# Project Night Sky window in front first.
param([int]$Seconds = 15, [switch]$Wheel, [string]$Out)

$ErrorActionPreference = 'Stop'
$nightsky = Join-Path $env:LOCALAPPDATA 'Project Night Sky\nightsky.exe'

function Main {
    Get-Process nightskyd | Sort-Object WorkingSet64 -Descending | Select-Object -First 1
}

function Sample([string]$name, [int]$seconds, [scriptblock]$during) {
    $before = (Main).TotalProcessorTime
    $t0 = Get-Date
    $job = if ($during) { & $during }
    Start-Sleep -Seconds $seconds
    $elapsed = ((Get-Date) - $t0).TotalMilliseconds
    $after = Main
    $row = [pscustomobject]@{
        state    = $name
        private  = [math]::Round($after.PrivateMemorySize64 / 1MB, 1)
        working  = [math]::Round($after.WorkingSet64 / 1MB, 1)
        threads  = $after.Threads.Count
        handles  = $after.HandleCount
        cpu      = [math]::Round(($after.TotalProcessorTime - $before).TotalMilliseconds / $elapsed * 100, 2)
    }
    if ($job) { $job | Wait-Process -ErrorAction SilentlyContinue }
    $row
}

$rows = @()
$rows += Sample 'idle' $Seconds $null

& $nightsky switcher open | Out-Null
$rows += Sample 'switcher open' 5 $null
& $nightsky switcher cancel | Out-Null
Start-Sleep -Seconds 2

& $nightsky dashboard open | Out-Null
$rows += Sample 'dashboard open' 5 $null
& $nightsky dashboard close | Out-Null
Start-Sleep -Seconds 2

if ($Wheel) {
    $rows += Sample 'wheel open, still' 6 {
        Start-Process -FilePath $nightsky -ArgumentList 'press', 'side_left_lower', '7000' -WindowStyle Hidden -PassThru
    }
    Start-Sleep -Seconds 3
}

$rows += Sample 'idle after' $Seconds $null

$rows | Format-Table -AutoSize
if ($Out) {
    $rows | ConvertTo-Json | Set-Content $Out
}
