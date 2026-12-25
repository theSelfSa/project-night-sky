# Writes THIRD-PARTY-NOTICES.md and licences\LIBRARIES.txt from what the Rust and
# web builds really use. Both are kept in git. Run it after changing a package;
# tools\release.ps1 stops when they don't match the packages.
#
#   pwsh -File tools\notices.ps1 [-Check]
#
# -Check writes nothing and fails when the lists of packages are out of date.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$meta = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json -Depth 100
if ($LASTEXITCODE) { throw 'cargo metadata failed' }
$ours = @($meta.workspace_members)
$byId = @{}
$meta.packages | ForEach-Object { $byId[$_.id] = $_ }
$nodes = @{}
$meta.resolve.nodes | ForEach-Object { $nodes[$_.id] = $_ }

# What's inside the shipped programs. Build-only and test-only crates aren't, nor
# are macros, which run in the compiler. A "-src" crate is: it's a build crate
# that carries the C or C++ code its parent compiles in. What it needs itself isn't.
$seen = @{}
$todo = [System.Collections.Generic.Queue[string]]::new()
$ours | ForEach-Object { $todo.Enqueue($_) }
while ($todo.Count) {
    $id = $todo.Dequeue()
    foreach ($dep in $nodes[$id].deps) {
        $crate = $byId[$dep.pkg]
        $kinds = @($dep.dep_kinds | ForEach-Object { $_.kind ?? 'normal' })
        $inside = 'normal' -in $kinds -or ('build' -in $kinds -and $crate.name -match '-src$')
        $macro = @($crate.targets | Where-Object { 'proc-macro' -in $_.kind }).Count -gt 0
        if ($inside -and -not $macro -and -not $seen[$dep.pkg] -and $dep.pkg -notin $ours) {
            $seen[$dep.pkg] = $true
            if ('normal' -in $kinds) { $todo.Enqueue($dep.pkg) }
        }
    }
}
$crates = @($seen.Keys | ForEach-Object { $byId[$_] } | Sort-Object name, version)
$rows = $crates | ForEach-Object { "| $($_.name) | $($_.version) | $($_.license ?? 'see its source') |" }

# The web packages, with the ones they bring.
$modules = 'apps\settings\node_modules'
$web = @{}
$names = [System.Collections.Generic.Queue[string]]::new()
(Get-Content apps\settings\package.json -Raw | ConvertFrom-Json).dependencies.PSObject.Properties | ForEach-Object { $names.Enqueue($_.Name) }
while ($names.Count) {
    $name = $names.Dequeue()
    if ($web[$name]) { continue }
    $file = "$modules\$name\package.json"
    if (-not (Test-Path $file)) { throw "$name isn't in $modules. Run npm ci in apps\settings first." }
    $web[$name] = Get-Content $file -Raw | ConvertFrom-Json
    $web[$name].dependencies.PSObject.Properties | ForEach-Object { if ($_) { $names.Enqueue($_.Name) } }
}
$packages = @($web.Values | Sort-Object name)
$node = $packages | ForEach-Object { "| $($_.name) | $($_.version) | $($_.license) |" }

if ($Check) {
    # The notices list every package, and the texts name every one.
    $listed = Get-Content THIRD-PARTY-NOTICES.md
    $texts = Get-Content licences\LIBRARIES.txt
    $now = @($rows) + @($node)
    $was = @($listed | Where-Object { $_ -match '^\| (?!Crate \||Package \||---)[^|]+ \| \d[^|]* \| [^|]+ \|$' })
    $wrong = @(Compare-Object $was $now | ForEach-Object { $_.InputObject })
    $unnamed = @($crates + $packages | Where-Object { "  $($_.name) $($_.version)" -cnotin $texts } | ForEach-Object { "$($_.name) $($_.version)" })
    if ($wrong -or $unnamed) {
        $wrong + $unnamed | ForEach-Object { Write-Host "  $_" }
        throw 'The licence lists are out of date. Run tools\notices.ps1 and commit what it writes.'
    }
    Write-Host "The licences of $($now.Count) packages are listed"
    exit 0
}

# ---------------------------------------------------------------- the texts

# Licences whose terms the installed files meet. Any other is told of below.
$known = 'MIT', 'MIT-0', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'Unicode-3.0', 'Unicode-DFS-2016', 'MPL-2.0', 'CC0-1.0', '0BSD', 'BSL-1.0', 'Unlicense'
$isMit = 'Permission is hereby granted, free of charge'
$isCopyright = '^\W*(Portions |Parts )?(Copyright\b|\u00A9).*(\d{4}|\([cC]\)|\u00A9|\bThe\b|\bby\b)'

function Read-Text([string]$file) {
    $lines = (Get-Content $file -Raw -Encoding utf8).TrimStart([char]0xFEFF) -replace "`r", '' -split "`n" | ForEach-Object { $_.TrimEnd() }
    ($lines -join "`n").Trim("`n")
}

# A text's copyright lines. In Apache's the one line is a form to fill in.
function Get-Owners([string]$text) {
    $text -split "`n" | Where-Object { $_ -cmatch $isCopyright -and $_ -notmatch '\[yyyy\]|\{yyyy\}|copyright (notice|holder|owner|licen[cs]e)' } | ForEach-Object { $_.Trim() }
}

# "MIT OR Apache-2.0" is a choice, and MIT is taken where it's offered.
function Test-MitOffered([string]$licence) {
    $licence -notmatch '\bAND\b' -and ($licence -split '\s+OR\s+|\s*/\s*').Trim('(', ')', ' ') -ccontains 'MIT'
}

# The licence files a package ships, from its own folder and from the code it
# carries from others. With MIT offered, a folder's MIT text stands for the rest.
function Get-Texts([string]$folder, [string]$licence) {
    $files = Get-ChildItem $folder -Recurse -File | Where-Object { $_.Name -match '^(licen[cs]e|copying|copyright|notice|unlicense)' -and $_.Extension -notin '.rs', '.html', '.js', '.ts' }
    foreach ($group in $files | Group-Object DirectoryName) {
        $own = $group.Name -eq (Get-Item $folder).FullName
        $read = @($group.Group | Sort-Object Name | ForEach-Object { [pscustomobject]@{ Name = $_.Name; Text = Read-Text $_.FullName } })
        $mit = @($read | Where-Object { $_.Text.Contains($isMit) })
        if ($mit -and (-not $own -or (Test-MitOffered $licence))) {
            # A notice, or a word on copyright, stays beside it. An MIT text that names
            # nobody takes the names from the others.
            if ($own -and -not @($mit | Where-Object { Get-Owners $_.Text })) {
                $owners = @($read | ForEach-Object { Get-Owners $_.Text } | Select-Object -Unique)
                if ($owners) { $mit[0].Text = ($owners -join "`n") + "`n`n" + $mit[0].Text }
            }
            $read = @($mit) + @($read | Where-Object { -not $_.Text.Contains($isMit) -and $_.Name -match '^(notice|copyright)' })
        }
        $read | ForEach-Object { $_.Text }
    }
}

function Get-People($authors) {
    (@($authors) | ForEach-Object { ($_ -replace '\s*<[^>]*>', '').Trim() } | Where-Object { $_ }) -join ', '
}

# Texts that are the same but for the copyright lines go once, with each
# package's own lines under its name.
$groups = [ordered]@{}
function Add-Text([string]$who, [string]$text) {
    $lines = $text -split "`n"
    $copyright = @(Get-Owners $text)
    $body = @($lines | Where-Object { $_.Trim() -cnotin $copyright })
    $key = ($body -join ' ') -replace '\s+', ' '
    if (-not $groups.Contains($key)) {
        $shown = ($body -join "`n") -replace "`n{3,}", "`n`n"
        $groups[$key] = [pscustomobject]@{ Text = $shown.Trim("`n"); Who = [System.Collections.Generic.List[string]]::new() }
    }
    $entry = (@("  $who") + ($copyright | ForEach-Object { "      $_" })) -join "`n"
    if (-not $groups[$key].Who.Contains($entry)) { $groups[$key].Who.Add($entry) }
}

$standard = @{
    'MIT' = @'
MIT License

@@

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
'@
    'BSD-3-Clause' = @'
@@

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
'@
}

# From the WebView2 package (Microsoft.Web.WebView2 on nuget.org).
$loader = @'
Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
'@ -replace "`r", ''

$without = @()
$flagged = @()
foreach ($crate in $crates) {
    $who = "$($crate.name) $($crate.version)"
    $licence = "$($crate.license)"
    # MPL asks that people are told where the source is.
    $shown = if ($licence -match 'MPL-2\.0') { "$who`n      Source: https://crates.io/crates/$($crate.name)/$($crate.version)" } else { $who }
    if (-not (Test-MitOffered $licence)) {
        $flagged += @($licence -split '\s+(?:OR|AND)\s+|/' | ForEach-Object { $_.Trim('(', ')', ' ') } | Where-Object { $_ -notin $known } | ForEach-Object { "$who ($_)" })
    }
    $texts = @(Get-Texts (Split-Path $crate.manifest_path) $licence)
    if (-not $texts) {
        $kind = if (Test-MitOffered $licence) { 'MIT' } else { $licence }
        $people = Get-People $crate.authors
        $text = if ($kind -eq 'MPL-2.0') {
            $mpl = $crates | Where-Object { $_.license -eq 'MPL-2.0' } | ForEach-Object { Get-ChildItem (Split-Path $_.manifest_path) -Filter 'LICENSE*' } | Select-Object -First 1
            Read-Text $mpl.FullName
        } elseif ($standard[$kind]) {
            $standard[$kind].Replace('@@', "Copyright (c) $($people ? $people : "The $($crate.name) authors")")
        } else { throw "$who ships no licence file, and there's no standard text here for $licence" }
        $texts = @($text -replace "`r", '')
        $without += "$who ($licence)"
    }
    $texts | ForEach-Object { Add-Text $shown $_ }
}
foreach ($package in $packages) {
    $texts = @(Get-Texts "$modules\$($package.name)" $package.license)
    if (-not $texts) { throw "$($package.name) ships no licence file" }
    if (-not (Test-MitOffered $package.license)) { $flagged += "$($package.name) ($($package.license))" }
    $texts | ForEach-Object { Add-Text "$($package.name) $($package.version)" $_ }
}

# Two parts no package lists: Rust's standard library, and Microsoft's loader,
# which webview2-com-sys carries ready built and without its licence.
$rust = "$(rustc --print sysroot)\share\doc\rust"
$notices = Get-Content "$rust\COPYRIGHT-library.html" -Raw
$release = (rustc --version) -replace '^rustc (\S+).*', '$1'
Add-Text "Rust standard library $release" ($standard['MIT'].Replace('@@', "Copyright (c) The Rust Project Developers (see https://thanks.rust-lang.org)`nCopyright (c) 2014 Alex Crichton`nCopyright (c) 2019 The Crossbeam Project Developers") -replace "`r", '')
Add-Text "Rust standard library $release, its Unicode tables" ("Copyright (c) 1991-2024 Unicode, Inc`n`n" + (Read-Text "$rust\licenses\Unicode-3.0.txt"))
foreach ($part in 'hashbrown', 'rustc-demangle', 'cfg-if') {
    $at = [regex]::Matches($notices, "<h3>[^<]*\b($([regex]::Escape($part))-\d[^<]*)</h3>(.*?)(?=<h3>|\z)", 'Singleline') | Sort-Object { [version]($_.Groups[1].Value -replace '^.*-') } | Select-Object -Last 1
    $mit = [regex]::Matches($at.Groups[2].Value, '<pre>(.*?)</pre>', 'Singleline') | ForEach-Object { [System.Net.WebUtility]::HtmlDecode($_.Groups[1].Value) } | Where-Object { $_.Contains($isMit) } | Select-Object -First 1
    if (-not $mit) { throw "$part isn't in Rust's own notices" }
    Add-Text "$($at.Groups[1].Value), in the Rust standard library" (($mit -replace "`r", '' -split "`n" | ForEach-Object { $_.TrimEnd() }) -join "`n").Trim("`n")
}
Add-Text 'Microsoft WebView2 loader, in webview2-com-sys' $loader

$rule = '=' * 80
$parts = $groups.Values | ForEach-Object { "$rule`n$($_.Who -join "`n")`n$('-' * 80)`n`n$($_.Text)`n" }
$libraries = @"
The licences of the libraries inside Project Night Sky

These are the Rust crates and web packages that Project Night Sky's programs are built from, with
the licence of each. A text that several share is here once, under the names of all of
them. A package's own copyright lines are under its name. Where a package offers a
choice of licences that includes MIT, Project Night Sky uses it under MIT.

THIRD-PARTY-NOTICES.md lists the fonts, word lists and adapted code as well.

$($parts -join "`n")
"@ -replace "`r", ''
New-Item licences -ItemType Directory -Force | Out-Null
Set-Content licences\LIBRARIES.txt ($libraries.TrimEnd("`n") + "`n") -Encoding utf8NoBOM -NoNewline

$text = @"
# Third-party notices

Project Night Sky uses the work below, under these licences. An installed Project Night Sky has this file in its
``licences`` folder, with the licence of each font beside it and, in LIBRARIES.txt, the licence of
each Rust crate and web package inside the programs.

## Fonts and word lists

| Item | Licence |
| --- | --- |
| Chakra Petch (https://github.com/m4rc1e/Chakra-Petch) | SIL Open Font License 1.1, in chakra_petch_OFL.txt. Copyright 2018 The Chakra Petch Project Authors. |
| JetBrains Mono (https://github.com/JetBrains/JetBrainsMono) | SIL Open Font License 1.1, in jetbrains_mono_OFL.txt. Copyright 2020 The JetBrains Mono Project Authors. |
| Barlow Condensed (https://github.com/jpt/barlow) | SIL Open Font License 1.1, in barlow_condensed_OFL.txt. Copyright 2017 The Barlow Project Authors. |
| Newsreader (https://github.com/productiontype/Newsreader) | SIL Open Font License 1.1, in newsreader_OFL.txt. Copyright 2020 The Newsreader Project Authors. |
| Nunito (https://github.com/googlefonts/nunito) | SIL Open Font License 1.1, in nunito_OFL.txt. Copyright 2014 The Nunito Project Authors. |
| Outfit (https://github.com/Outfitio/Outfit-Fonts) | SIL Open Font License 1.1, in outfit_OFL.txt. Copyright 2021 The Outfit Project Authors. |
| Shippori Mincho B1 (https://github.com/fontdasu/ShipporiMincho) | SIL Open Font License 1.1, in shippori_mincho_b1_OFL.txt. Copyright 2021 The Shippori Mincho Project Authors. Changed: cut down to fewer letters. |
| Yuji Syuku (https://github.com/Kinutafontfactory/Yuji) | SIL Open Font License 1.1, in yuji_syuku_OFL.txt. Copyright 2021 The Yuji Project Authors. Changed: only the letters the lock screen draws. |
| Tilt Neon (https://github.com/googlefonts/Tilt-Fonts) | SIL Open Font License 1.1, in tilt_neon_OFL.txt. Copyright 2019 The Tilt Project Authors. Changed: only the letters the lock screen draws, at its upright setting. |
| english-10k.txt, from orgtre's google-books-ngram-frequency (https://github.com/orgtre/google-books-ngram-frequency), from the Google Books Ngram corpus v3 (https://books.google.com/ngrams) | CC BY 3.0 (https://creativecommons.org/licenses/by/3.0/). Changed: counts dropped, lowercased, only words of letters and apostrophes, some words left out. |
| people-places.txt: given names from the Social Security Administration's baby names (https://www.ssa.gov/oact/babynames/limits.html); surnames and US city and state populations from the U.S. Census Bureau (https://www.census.gov); world cities from GeoNames (https://www.geonames.org) | SSA and Census data: US government works, public domain. Source: U.S. Census Bureau. GeoNames: CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed: only names kept, lowercased, split into words, ordered by count, some words left out. |

## C code built in

| Item | Licence |
| --- | --- |
| MinHook (https://github.com/TsudaKageyu/minhook), with Hacker Disassembler Engine 32 C and 64 C, built into nightsky-glass.dll by the minhook crate | BSD-2-Clause. Copyright (C) 2009-2017 Tsuda Kageyu; Copyright (c) 2008-2009, Vyacheslav Patkov. |

``````
MinHook - The Minimalistic API Hooking Library for x64/x86
Copyright (C) 2009-2017 Tsuda Kageyu.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

================================================================================
Portions of this software are Copyright (c) 2008-2009, Vyacheslav Patkov.
================================================================================
Hacker Disassembler Engine 32 C
Copyright (c) 2008-2009, Vyacheslav Patkov.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE REGENTS OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

-------------------------------------------------------------------------------
Hacker Disassembler Engine 64 C
Copyright (c) 2008-2009, Vyacheslav Patkov.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE REGENTS OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
``````

## Adapted source code

The wallpaper picker's card engine (crates/nightsky-daemon/src/island/wallpick/engine
and crates/nightsky-daemon/shaders/pick/item.wgsl) is adapted from skwd-wall by liixini
(https://github.com/liixini/skwd-wall), at commit 79fdbd6bc43084b38d4388280468c8f4d6f052cc:
its card layouts, hand, motion, frame timing, thumbnail atlas and card shader. Each
adapted file says so at its top. Changed: rewritten for Direct3D 11 and Project Night Sky's own
springs, parts the picker doesn't use left out, a circle shape added.

``````
MIT License

Copyright (c) 2025-2026 liixini

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
``````

The wallpaper transitions in crates/nightsky-paperfx are skwd-paper's by liixini
(https://github.com/liixini/skwd-paper), at commit ab6d71d6abaeb0f519003c11ff968c9dc296ed11:
its GLSL shaders (kept unchanged in crates/nightsky-paperfx/skwd), the code that composes
them, its list of transitions, their timing and its random choice, and the families of
skwd-deck (https://github.com/liixini/skwd-deck). Same MIT License as above. Changed:
translated to HLSL for Direct3D 11 when Project Night Sky is built, and sand grains drawn as squares
instead of points.

Nineteen of those shaders are skwd-paper's ports of gl-transitions
(https://github.com/gl-transitions/gl-transitions, at commit
d46ed97aadcb686466821bd98fa2359761de4bb5): crosswarp by Eke Péter, morph by paniq,
CircleCrop by fkuteken, ColourDistance by P-Seebauer, Directional by Gaëtan Renaudeau,
DirectionalScaled by Thibaut Foussard, GlitchDisplace by Matt DesLauriers,
PolkaDotsCurtain by bobylito, PuzzleRight by JustKirillS, crosshatch by pthrasher,
directionalwipe, fadecolor and randomsquares by gre, parametric_glitch by Yoni Maltsman,
perlin by Rich Harris, GlitchMemories by Gunnar Roth (based on work from natewave),
luminance_melt by 0gust1, CrossZoom by rectalogic and Mosaic by Xaychru. Each file names
its original.

``````
MIT License

Copyright (c) 2017-present gl-transitions contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

Note: Individual transitions in the transitions/ directory may have their own
license specified in their file header comments. When no license is specified,
the transition is covered by this MIT license.
``````

The heat-melt transition includes the simplex noise of webgl-noise by Ian McEwan
(https://github.com/ashima/webgl-noise).

``````
MIT License

Copyright (C) 2011 by Ashima Arts (Simplex noise)
Copyright (C) 2011-2016 by Stefan Gustavson (Classic noise and others)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
``````

The studio transitions' environment map is from three.js (https://github.com/mrdoob/three.js).

``````
The MIT License

Copyright © 2010-2025 three.js authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
``````

## Rust crates

| Crate | Version | Licence |
| --- | --- | --- |
$($rows -join "`n")

## Web packages

| Package | Version | Licence |
| --- | --- | --- |
$($node -join "`n")
"@
Set-Content THIRD-PARTY-NOTICES.md "$text`n" -Encoding utf8NoBOM -NoNewline
Write-Host "Wrote $($rows.Count + $node.Count) entries, and $($groups.Count) texts ($([math]::Round((Get-Item licences\LIBRARIES.txt).Length / 1KB)) KB)"
if ($without) { Write-Host "No licence file of their own, so the standard text of the licence they name:"; $without | ForEach-Object { Write-Host "  $_" } }
if ($flagged) { Write-Warning "Licences to look at by hand: $($flagged -join ', ')" }
