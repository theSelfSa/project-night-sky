# Packs this folder into a .vsix and installs it into VS Code for the current user.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$out = Join-Path $env:TEMP 'nightsky-vscode.vsix'
Push-Location $here
try {
    npx --yes @vscode/vsce@3 package --allow-missing-repository --skip-license -o $out
    code --install-extension $out --force
    Write-Host 'Project Night Sky for VS Code installed. Reload VS Code windows to start it.'
} finally {
    Pop-Location
}
