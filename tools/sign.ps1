# Signs an installer for the updater and writes the latest.json the app reads to
# find it, both beside the installer. They go on the Releases page together.
#
#   pwsh -File tools\sign.ps1 <installer> [-Local]
#
# TAURI_SIGNING_PRIVATE_KEY_PATH points at the key, which stays on this PC. Only
# an installer GitHub built from the public code is signed, unless -Local says
# it was built here, to try it.
param([Parameter(Mandatory)][string]$Installer, [switch]$Local)

$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Installer
$version = [regex]::Match($file.Name, '^ProjectNightSky-(\d+\.\d+\.\d+)-setup\.exe$').Groups[1].Value
if (-not $version) { throw "$($file.Name) isn't named ProjectNightSky-<version>-setup.exe" }
if (-not $env:TAURI_SIGNING_PRIVATE_KEY_PATH) { throw 'TAURI_SIGNING_PRIVATE_KEY_PATH is not set' }
if (-not $Local) {
    gh attestation verify $file.FullName -R theSelfSa/project-night-sky --signer-workflow theSelfSa/project-night-sky/.github/workflows/release.yml
    if ($LASTEXITCODE) { throw "GitHub doesn't vouch for $($file.Name), so it wasn't signed" }
}
$sig = "$($file.FullName).sig"
# A signature left from an earlier build wouldn't match this one.
Remove-Item -LiteralPath $sig -ErrorAction SilentlyContinue
Push-Location (Join-Path $PSScriptRoot '..\apps\settings')
try { npx tauri signer sign --app-version $version $file.FullName | Out-Null } finally { Pop-Location }
if ($LASTEXITCODE -or -not (Test-Path -LiteralPath $sig)) { throw 'The updater signature was not made' }
@{
    version = $version
    pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = @{ 'windows-x86_64' = @{
        signature = (Get-Content -LiteralPath $sig -Raw).Trim()
        url = "https://github.com/theSelfSa/project-night-sky/releases/download/v$version/$($file.Name)"
    } }
} | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $file.DirectoryName 'latest.json')
Write-Host "Signed for the updater: put $($file.Name) and latest.json on the release" -ForegroundColor Green
