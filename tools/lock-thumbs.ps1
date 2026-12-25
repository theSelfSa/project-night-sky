# Draws the pictures of the lock screen's designs for Settings, from the designs
# themselves: run it after changing one.
param([int]$Width = 480, [int]$Height = 300)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$from = Join-Path ([IO.Path]::GetTempPath()) "nightsky-lock-thumbs-$PID"
$to = Join-Path $root 'apps\settings\src\lock'
New-Item -ItemType Directory -Force $from, $to | Out-Null
Push-Location $root
try {
    # Drawn larger, so that lines this thin come out smooth.
    cargo run -q -p nightsky-lockart --example shot -- all (Join-Path $from 'd.png') --size "$($Width * 4)x$($Height * 4)" --time 22:24:10 --date 2026-12-22 --24
    if ($LASTEXITCODE -ne 0) { throw 'the designs were not drawn' }
    Add-Type -AssemblyName System.Drawing
    $jpg = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -EQ 'image/jpeg'
    $how = [Drawing.Imaging.EncoderParameters]::new(1)
    $how.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality, [long]86)
    foreach ($png in Get-ChildItem $from -Filter 'd-*.png') {
        $large = [Drawing.Image]::FromFile($png.FullName)
        $small = [Drawing.Bitmap]::new($Width, $Height)
        $g = [Drawing.Graphics]::FromImage($small)
        $g.InterpolationMode = 'HighQualityBicubic'
        $g.PixelOffsetMode = 'HighQuality'
        $g.DrawImage($large, 0, 0, $Width, $Height)
        $small.Save((Join-Path $to ($png.BaseName.Substring(2) + '.jpg')), $jpg, $how)
        $g.Dispose(); $small.Dispose(); $large.Dispose()
    }
    Write-Host "$((Get-ChildItem $to -Filter *.jpg).Count) pictures in $to"
} finally {
    Pop-Location
    Remove-Item $from -Recurse -Force
}
