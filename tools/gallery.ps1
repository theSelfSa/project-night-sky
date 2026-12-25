<#
.SYNOPSIS
  One page with every built-in theme, dark and light, to judge them side by side.

.DESCRIPTION
  Draws with nightskyd's own offline renderers (nothing running is touched):
    nightskyd --thumbnails <dir> dark|light          the theme browser's cards
    NIGHTSKY_PREVIEW_THEMES=1 nightskyd --preview      each theme's System wheel, Games ring and Type wheel
    NIGHTSKY_PREVIEW_ISLAND=<id> nightskyd --preview   each theme's island
  then turns the pictures into PNGs and writes index.html beside them. A theme
  with one look is shown once, in that look. Stars on the page are kept in the
  browser, and "Copy picks" puts the starred ids on the clipboard.

.EXAMPLE
  cargo build --release -p nightsky-daemon
  pwsh tools/gallery.ps1                      # target/gallery/index.html
  pwsh tools/gallery.ps1 -Themes dusk,grid    # just those
  pwsh tools/gallery.ps1 -NoIsland            # wheels and cards only, much quicker
  pwsh tools/gallery.ps1 -Start               # target/gallery/start.html: every Start style
  pwsh tools/gallery.ps1 -Start -StartStyles deck -Themes graphite,washi

  -Start draws Project Night Sky's Start sheet instead (NIGHTSKY_PREVIEW_START): each style in
  every theme and look it has, at 1366 x 768 and 2560 x 1440. All eleven styles
  in every theme is over a thousand pictures; -StartStyles and -Themes narrow it.
#>
param(
    [string]$NightSkyd = (Join-Path $PSScriptRoot '..\target\release\nightskyd.exe'),
    [string]$Out = (Join-Path $PSScriptRoot '..\target\gallery'),
    [string[]]$Themes,
    [switch]$NoIsland,
    # Start's sheet instead of the themes' wheels and islands.
    [switch]$Start,
    # The Start styles to draw: 'all', or ids such as deck,orbit.
    [string[]]$StartStyles = @('all'),
    # Keep the raw BMPs the previews write (about 16 MB each).
    [switch]$KeepRaw
)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..')
$NightSkyd = (Resolve-Path $NightSkyd).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$raw = Join-Path $Out 'raw'
$img = Join-Path $Out 'img'
New-Item -ItemType Directory -Force $raw, $img | Out-Null

# The built-in themes in the order Settings lists them.
$resolve = Get-Content (Join-Path $repo 'crates\nightsky-theme\src\resolve.rs') -Raw
$list = [regex]::Match($resolve, 'const BUILT_IN[^=]*=\s*built_in!\[([^\]]*)\]').Groups[1].Value
$ids = [regex]::Matches($list, '"([a-z0-9-]+)"') | ForEach-Object { $_.Groups[1].Value }
# -File passes "a,b" as one string.
if ($Themes) { $pick = $Themes -split "," | ForEach-Object { $_.Trim() }; $ids = $ids | Where-Object { $_ -in $pick } }
$info = @{}
foreach ($id in $ids) {
    $json = Get-Content (Join-Path $repo "crates\nightsky-theme\themes\$id.json") -Raw | ConvertFrom-Json
    $modes = if ($json.modes) { @($json.modes) } else { @('dark') }
    $info[$id] = [pscustomobject]@{ Name = $json.name; Description = $json.description; Modes = $modes }
}

# Premultiplied BGRA BMPs over a backdrop, cropped to the middle, saved as PNG.
# The pixel work is C# on plain bytes; System.Drawing is used from PowerShell.
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
public static class GalleryPixels {
    // The middle cw x ch of a BMP (all of it when 0), flattened over a plain desktop.
    public static byte[] Flatten(byte[] b, int cw, int ch, bool light, out int ow, out int oh) {
        int w = BitConverter.ToInt32(b, 18), h = Math.Abs(BitConverter.ToInt32(b, 22));
        ow = cw > 0 ? Math.Min(cw, w) : w; oh = ch > 0 ? Math.Min(ch, h) : h;
        int left = (w - ow) / 2, top = (h - oh) / 2;
        var px = new byte[ow * oh * 4];
        for (int y = 0; y < oh; y++)
        for (int x = 0; x < ow; x++) {
            // Blue, green, red: a quiet slate for dark looks, pale grey for light ones.
            int[] under = light ? new[] { 226 - y * 16 / oh, 222 - y * 16 / oh, 218 - y * 16 / oh } : new[] { 52 - y * 20 / oh, 44 - y * 18 / oh, 40 - y * 16 / oh };
            int at = 54 + ((top + y) * w + left + x) * 4;
            int a = b[at + 3], o = (y * ow + x) * 4;
            for (int c = 0; c < 3; c++) px[o + c] = (byte)Math.Min(255, b[at + c] + under[c] * (255 - a) / 255);
            px[o + 3] = 255;
        }
        return px;
    }
}
"@
function ConvertTo-Png([string]$Bmp, [string]$Png, [int]$Width, [int]$Height, [bool]$Light) {
    $w = 0; $h = 0
    $px = [GalleryPixels]::Flatten([IO.File]::ReadAllBytes($Bmp), $Width, $Height, $Light, [ref]$w, [ref]$h)
    $bm = [System.Drawing.Bitmap]::new($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $d = $bm.LockBits([System.Drawing.Rectangle]::new(0, 0, $w, $h), 'WriteOnly', 'Format32bppArgb')
        [Runtime.InteropServices.Marshal]::Copy($px, 0, $d.Scan0, $px.Length)
        $bm.UnlockBits($d)
        $bm.Save($Png, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $bm.Dispose() }
}

# nightskyd is a windowed program, so PowerShell would not wait for it on its own.
function Invoke-NightSkyd([string[]]$ArgList, [hashtable]$Env) {
    foreach ($k in $Env.Keys) { Set-Item "env:$k" $Env[$k] }
    try {
        $quoted = $ArgList | ForEach-Object { '"' + $_ + '"' }
        $run = Start-Process -FilePath $NightSkyd -ArgumentList $quoted -Wait -PassThru -NoNewWindow
        if ($run.ExitCode -ne 0) { throw "nightskyd $($ArgList -join ' ') failed with $($run.ExitCode)" }
    } finally {
        foreach ($k in $Env.Keys) { Remove-Item "env:$k" -ErrorAction SilentlyContinue }
    }
}

if ($Start) {
    # nightskyd writes start-<style>-<theme>-<mode>-<screen>.png; the page groups them.
    $startDir = Join-Path $Out 'start'
    if (Test-Path $startDir) { Remove-Item -Recurse -Force $startDir }
    New-Item -ItemType Directory -Force $startDir | Out-Null
    $styles = $StartStyles -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ }
    $only = @{}
    if ($Themes) { $only['NIGHTSKY_PREVIEW_START_THEMES'] = ($ids -join ',') }
    foreach ($style in $styles) {
        Write-Host "start, $style"
        Invoke-NightSkyd @('--preview', $startDir) ($only + @{ NIGHTSKY_PREVIEW_START = $style })
    }
    $files = Get-ChildItem $startDir -Filter 'start-*.png' | Sort-Object Name
    $byStyle = [ordered]@{}
    foreach ($f in $files) {
        $style = ($f.BaseName -split '-')[1]
        if (-not $byStyle.Contains($style)) { $byStyle[$style] = [System.Collections.Generic.List[object]]::new() }
        $byStyle[$style].Add($f)
    }
    $enc = { param($s) [System.Net.WebUtility]::HtmlEncode($s) }
    $sections = foreach ($style in $byStyle.Keys) {
        $groups = foreach ($id in $ids) {
            $mine = $byStyle[$style] | Where-Object { $_.BaseName -match "^start-$style-$([regex]::Escape($id))-(dark|light)-" }
            if (-not $mine) { continue }
            $figs = foreach ($f in $mine) {
                $caption = ($f.BaseName -replace "^start-$style-$([regex]::Escape($id))-", '') -replace '-', ', '
                "<figure><a href=`"start/$($f.Name)`" target=`"_blank`"><img loading=`"lazy`" src=`"start/$($f.Name)`" alt=`"$(& $enc "$($info[$id].Name), $caption")`"></a><figcaption>$(& $enc $caption)</figcaption></figure>"
            }
            "<div class=`"theme`"><h3>$(& $enc $info[$id].Name) <code>$id</code></h3><div class=`"strip`">$($figs -join '')</div></div>"
        }
        "<section id=`"$style`"><h2>$style</h2>$($groups -join "`n")</section>"
    }
    $nav = ($byStyle.Keys | ForEach-Object { "<a href=`"#$_`">$_</a>" }) -join ''
    $page = @"
<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Night Sky Start</title>
<style>
:root { --bg: #15161a; --fg: #e8e6e1; --dim: #9a978f; --line: #2c2d33; }
@media (prefers-color-scheme: light) { :root { --bg: #f4f2ee; --fg: #1d1c1a; --dim: #6b6862; --line: #dcd8d0; } }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.45 "Segoe UI", system-ui, sans-serif; }
.top { position: sticky; top: 0; z-index: 1; background: var(--bg); border-bottom: 1px solid var(--line); padding: 10px 16px; display: flex; gap: 12px; align-items: center; flex-wrap: wrap; }
.top h1 { font-size: 17px; margin: 0 8px 0 0; } .top a { color: var(--dim); text-decoration: none; margin-right: 10px; }
main { padding: 8px 16px 48px; max-width: 1800px; margin: 0 auto; }
section { border-bottom: 1px solid var(--line); padding: 18px 0; } section h2 { margin: 0 0 8px; font-size: 22px; text-transform: capitalize; }
.theme h3 { margin: 12px 0 6px; font-size: 14px; } code { color: var(--dim); font-size: 12px; }
.strip { display: flex; gap: 10px; overflow-x: auto; padding-bottom: 8px; align-items: flex-start; }
figure { margin: 0; flex: none; } figure img { display: block; height: 260px; border-radius: 6px; border: 1px solid var(--line); }
figcaption { font-size: 12px; color: var(--dim); margin-top: 3px; }
@media (max-width: 700px) { figure img { height: 160px; } }
</style></head>
<body>
<div class="top"><h1>Night Sky Start</h1><nav>$nav</nav></div>
<main>
$($sections -join "`n")
</main>
</body></html>
"@
    Set-Content -Path (Join-Path $Out 'start.html') -Value $page -Encoding utf8
    Write-Host "Start gallery: $(Join-Path $Out 'start.html') ($($files.Count) pictures)"
    if (-not $KeepRaw) { Remove-Item -Recurse -Force $raw }
    return
}

# What each picture is, for the page: [file, caption].
$shots = @{}
foreach ($id in $ids) { $shots[$id] = @{ dark = [System.Collections.Generic.List[object]]::new(); light = [System.Collections.Generic.List[object]]::new() } }
$wheelParts = [ordered]@{ '' = 'System wheel'; '.games' = 'Games ring'; '.type' = 'Type wheel' }
$islandParts = [ordered]@{ 'notice@100' = 'Notice arriving'; 'notice' = 'Notice'; 'now-playing' = 'Now playing'; 'activities' = 'Music and timer'; 'volume' = 'Volume'; 'chip' = 'Chip'; 'dashboard-0' = 'Dashboard' }

foreach ($mode in 'dark', 'light') {
    $wanted = $ids | Where-Object { $mode -in $info[$_].Modes }
    if (-not $wanted) { continue }
    Write-Host "cards, $mode"
    $cards = Join-Path $raw "cards-$mode"
    Invoke-NightSkyd @('--thumbnails', $cards, $mode) @{}
    $index = Get-Content (Join-Path $cards 'index.json') -Raw | ConvertFrom-Json
    foreach ($id in $wanted) {
        Copy-Item (Join-Path $cards $index.$id) (Join-Path $img "$id.$mode.card.png") -Force
        $shots[$id][$mode].Add(@("$id.$mode.card.png", 'Theme card'))
    }
    Write-Host "wheels, $mode"
    $wheels = Join-Path $raw "wheels-$mode"
    New-Item -ItemType Directory -Force $wheels | Out-Null
    Invoke-NightSkyd @('--preview', $wheels) @{ NIGHTSKY_PREVIEW_THEMES = '1'; NIGHTSKY_PREVIEW_MODE = $mode }
    foreach ($id in $wanted) {
        foreach ($part in $wheelParts.Keys) {
            $png = "$id.$mode.wheel$part.png"
            ConvertTo-Png (Join-Path $wheels "theme-$id$part.bmp") (Join-Path $img $png) 1280 1000 ($mode -eq 'light')
            $shots[$id][$mode].Add(@($png, $wheelParts[$part]))
        }
    }
    if ($NoIsland) { continue }
    foreach ($id in $wanted) {
        Write-Host "island, $id, $mode"
        $island = Join-Path $raw "island-$mode-$id"
        New-Item -ItemType Directory -Force $island | Out-Null
        Invoke-NightSkyd @('--preview', $island) @{ NIGHTSKY_PREVIEW_ISLAND = $id; NIGHTSKY_PREVIEW_MODE = $mode }
        foreach ($part in $islandParts.Keys) {
            $png = "$id.$mode.island.$($part -replace '@', '-').png"
            # The dashboard keeps its own name: it's drawn after the island's samples are named.
            $bmp = Join-Path $island "theme-$id.$part.bmp"
            if (-not (Test-Path $bmp)) { $bmp = Join-Path $island "$part.bmp" }
            ConvertTo-Png $bmp (Join-Path $img $png) 0 0 ($mode -eq 'light')
            $shots[$id][$mode].Add(@($png, $islandParts[$part]))
        }
    }
}
if (-not $KeepRaw) { Remove-Item -Recurse -Force $raw }

# The page.
$enc = { param($s) [System.Net.WebUtility]::HtmlEncode($s) }
$sections = foreach ($id in $ids) {
    $t = $info[$id]
    $looks = foreach ($mode in 'dark', 'light') {
        if ($shots[$id][$mode].Count -eq 0) { continue }
        $figs = foreach ($s in $shots[$id][$mode]) {
            $kind = if ($s[0] -like '*.island.*') { 'island' } elseif ($s[0] -like '*.card.*') { 'card' } else { 'wheel' }
            "<figure class=`"$kind`"><a href=`"img/$($s[0])`" target=`"_blank`"><img loading=`"lazy`" src=`"img/$($s[0])`" alt=`"$(& $enc "$($t.Name), $mode, $($s[1])")`"></a><figcaption>$(& $enc $s[1])</figcaption></figure>"
        }
        "<div class=`"look $mode`"><h3>$((Get-Culture).TextInfo.ToTitleCase($mode))</h3><div class=`"strip`">$($figs -join '')</div></div>"
    }
    $modes = ($t.Modes | ForEach-Object { (Get-Culture).TextInfo.ToTitleCase($_) }) -join ' + '
    @"
<section id="$id" data-id="$id">
  <header><button class="star" aria-pressed="false" title="Pick this theme">&#9734;</button><h2>$(& $enc $t.Name)</h2><span class="modes">$modes</span><code>$id</code></header>
  <p>$(& $enc $t.Description)</p>
  $($looks -join "`n  ")
</section>
"@
}
$nav = ($ids | ForEach-Object { "<a href=`"#$_`">$(& $enc $info[$_].Name)</a>" }) -join ''
$html = @"
<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Project Night Sky themes</title>
<style>
:root { --bg: #15161a; --fg: #e8e6e1; --dim: #9a978f; --line: #2c2d33; --pick: #f2b134; }
@media (prefers-color-scheme: light) { :root { --bg: #f4f2ee; --fg: #1d1c1a; --dim: #6b6862; --line: #dcd8d0; --pick: #b7791f; } }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.45 "Segoe UI", system-ui, sans-serif; }
.top { position: sticky; top: 0; z-index: 1; background: var(--bg); border-bottom: 1px solid var(--line); padding: 10px 16px; display: flex; gap: 12px; align-items: center; flex-wrap: wrap; }
.top h1 { font-size: 17px; margin: 0 8px 0 0; }
.top nav { display: flex; flex-wrap: wrap; gap: 4px 10px; font-size: 13px; }
.top a { color: var(--dim); text-decoration: none; } .top a:hover, .top a.picked { color: var(--fg); }
.top a.picked::before { content: "\2605 "; color: var(--pick); }
.picks { margin-left: auto; display: flex; gap: 8px; align-items: center; font-size: 13px; color: var(--dim); }
button { font: inherit; color: var(--fg); background: transparent; border: 1px solid var(--line); border-radius: 6px; padding: 4px 10px; cursor: pointer; }
main { padding: 8px 16px 48px; max-width: 1800px; margin: 0 auto; }
section { border-bottom: 1px solid var(--line); padding: 18px 0; }
section header { display: flex; align-items: baseline; gap: 10px; flex-wrap: wrap; }
section h2 { margin: 0; font-size: 22px; }
.modes { color: var(--dim); font-size: 13px; } code { color: var(--dim); font-size: 12px; }
.star { font-size: 20px; line-height: 1; padding: 2px 8px; border: none; color: var(--dim); }
.star[aria-pressed="true"] { color: var(--pick); }
section p { margin: 6px 0 12px; max-width: 80ch; color: var(--dim); }
.look h3 { margin: 10px 0 6px; font-size: 13px; text-transform: uppercase; letter-spacing: .08em; color: var(--dim); }
.strip { display: flex; gap: 10px; overflow-x: auto; padding-bottom: 8px; align-items: flex-start; }
figure { margin: 0; flex: none; }
figure img { display: block; border-radius: 6px; border: 1px solid var(--line); }
figure.card img { height: 300px; } figure.wheel img { height: 300px; } figure.island img { height: 105px; }
figcaption { font-size: 12px; color: var(--dim); margin-top: 3px; }
@media (max-width: 700px) { figure.card img, figure.wheel img { height: 180px; } figure.island img { height: 72px; } }
</style></head>
<body>
<div class="top"><h1>Project Night Sky themes</h1><nav>$nav</nav><div class="picks"><span id="count">No picks yet</span><button id="copy">Copy picks</button></div></div>
<main>
$($sections -join "`n")
</main>
<script>
const KEY = 'nightsky-gallery-picks';
let picks = new Set();
try { picks = new Set(JSON.parse(localStorage.getItem(KEY) || '[]')); } catch (e) {}
function show() {
  document.querySelectorAll('section').forEach(s => {
    const on = picks.has(s.dataset.id);
    const b = s.querySelector('.star'); b.setAttribute('aria-pressed', on); b.innerHTML = on ? '&#9733;' : '&#9734;';
    const a = document.querySelector('.top a[href="#' + s.dataset.id + '"]'); if (a) a.classList.toggle('picked', on);
  });
  document.getElementById('count').textContent = picks.size ? picks.size + ' picked' : 'No picks yet';
  try { localStorage.setItem(KEY, JSON.stringify([...picks])); } catch (e) {}
}
document.querySelectorAll('.star').forEach(b => b.addEventListener('click', () => {
  const id = b.closest('section').dataset.id; picks.has(id) ? picks.delete(id) : picks.add(id); show();
}));
document.getElementById('copy').addEventListener('click', async () => {
  const text = [...picks].join(', ') || '(none)';
  try { await navigator.clipboard.writeText(text); document.getElementById('count').textContent = 'Copied: ' + text; }
  catch (e) { prompt('Your picks', text); }
});
show();
</script>
</body></html>
"@
Set-Content -Path (Join-Path $Out 'index.html') -Value $html -Encoding utf8
Write-Host "Gallery: $(Join-Path $Out 'index.html')"
