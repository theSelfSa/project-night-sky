# Builds a release from a clean state of mind: runs every check, then builds all
# the programs and the installer, so nothing stale ends up in the bundle.
#
#   pwsh -File tools\release.ps1 [-SkipTests] [-Lint]
#
# The installer lands in target\release\bundle\nsis.
param([switch]$SkipTests, [switch]$Lint)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

function Run([string]$what, [scriptblock]$step) {
    Write-Host "== $what" -ForegroundColor Cyan
    & $step
    if ($LASTEXITCODE) { throw "$what failed" }
}

# Programs keep the paths of the source they were built from, for their error
# messages. The packages' are under your user folder, so those are shortened:
# for Rust here, and for the C++ in some packages through the compiler's own
# variable. These flags replace the ones in .cargo\config.toml, so its one is here too.
$packages = if ($env:CARGO_HOME) { $env:CARGO_HOME.TrimEnd('\') } else { "$env:USERPROFILE\.cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$packages=cargo") -join [char]0x1f
$env:CL = "/d1trimfile:`"$packages\\`" $env:CL".TrimEnd()

# The settings app lists these as resources and won't compile without them,
# and the bundle copies them. The helper and the lock screen go first: nightsky.exe
# carries their hashes and checks them before setting them up.
function Build-Programs {
    Run 'Helper' { cargo build --release -p nightsky-keys }
    Run 'Lock screen' { cargo build --release -p nightsky-lock }
    # Loaded into explorer: its panics unwind to a catch, so its own profile.
    Run 'Shell' { cargo build --profile shell -p nightsky-shell }
    # Loaded into the apps you pick for Glass; the same profile, and nightskyd
    # carries its hash and loads no other.
    Run 'Glass' { cargo build --profile shell -p nightsky-glass-hook }
    $env:NIGHTSKY_GLASS_SHA256 = (Get-FileHash target\shell\nightsky_glass_hook.dll -Algorithm SHA256).Hash.ToLowerInvariant()
    $env:NIGHTSKY_KEYS_SHA256 = (Get-FileHash target\release\nightsky-keys.exe -Algorithm SHA256).Hash.ToLowerInvariant()
    $env:NIGHTSKY_LOCK_SHA256 = (Get-FileHash target\release\nightsky-lock.exe -Algorithm SHA256).Hash.ToLowerInvariant()
    Run 'Programs' { cargo build --release -p nightsky-daemon -p nightsky-cli -p nightsky-live -p nightsky-index -p nightsky-look -p nightsky-menu -p nightsky-files }
}

Run 'Settings packages' { Push-Location apps\settings; npm ci; Pop-Location }
# The installer carries the licence of every package, so the lists must be this build's.
Run 'Licences' { pwsh -NoProfile -File tools\notices.ps1 -Check }
if (-not $SkipTests) {
    Run 'Settings types' { Push-Location apps\settings; npx tsc --noEmit; Pop-Location }
    Run 'Settings tests' { Push-Location apps\settings; npm test; Pop-Location }
    Run 'Settings web build' { Push-Location apps\settings; npm run build; Pop-Location }
}
Build-Programs
if (-not $SkipTests) {
    # How much of the processor Start takes at rest is measured by itself: beside
    # the many tests that draw at the same time, it's their waiting that counts.
    # So is the memory window motion's pictures leave: theirs would count too.
    $alone = 'idle_acts_keep_the_resting_budget', 'pictures_never_flown_do_not_pile_up'
    $skip = $alone | ForEach-Object { '--skip', $_ }
    Run 'Rust tests' { cargo test --workspace --release --no-fail-fast -- @skip }
    # As the whole workspace: on its own the program would be built all over again.
    foreach ($one in $alone) { Run "By itself: $one" { cargo test --workspace --release --bin nightskyd $one } }
}
if ($Lint) {
    Run 'Clippy' { cargo clippy --workspace --all-targets --release -- -D warnings }
}
# The workspace builds above can leave different programs behind, and the bundle
# needs the helper and the hash in nightsky.exe to agree. Nothing to do if they do.
Build-Programs
Run 'Settings and installer' { Push-Location apps\settings; npx tauri build; Pop-Location }

# GitHub changes spaces in file names, and the updater needs the exact address,
# so what goes on the Releases page has a name without any.
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$made = "target\release\bundle\nsis\Project Night Sky_${version}_x64-setup.exe"
$name = "ProjectNightSky-$version-setup.exe"
$out = "target\release\bundle\nsis\$name"
Copy-Item $made $out -Force
Write-Host "Built $((Resolve-Path $out).Path)" -ForegroundColor Green
# With the signing key, what the updater downloads too. CI builds go without.
if ($env:TAURI_SIGNING_PRIVATE_KEY_PATH) {
    Run 'Signature' { pwsh -NoProfile -File tools\sign.ps1 $out -Local }
} else {
    Write-Host 'Not signed for the updater: TAURI_SIGNING_PRIVATE_KEY_PATH is not set' -ForegroundColor Yellow
}
