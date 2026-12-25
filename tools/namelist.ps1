<#
.SYNOPSIS
  Makes typing's list of people's names and places.

.DESCRIPTION
  Typing with the dial knows names and places from
  crates/nightsky-engine/people-places.txt, one lowercase word a line. They rank
  after every common word (english-10k.txt, words.txt and names.txt), so a name
  never takes a common word's place in the bar; it fills places nothing common
  wants. This turns four public lists into that file and writes where they came
  from into the third-party notices.

  The lists, each downloaded by hand and unpacked:
    -Babies    the yobYYYY.txt files from the Social Security Administration's
               national baby names, https://www.ssa.gov/oact/babynames/names.zip
    -Surnames  Names_2010Census.csv from the Census Bureau's 2010 surnames,
               https://www2.census.gov/topics/genealogy/2010surnames/names.zip
    -Cities    the Census Bureau's 2025 city and town population estimates,
               https://www2.census.gov/programs-surveys/popest/datasets/2020-2025/cities/totals/sub-est2025.csv
    -World     cities15000.txt from GeoNames, CC BY 4.0,
               https://download.geonames.org/export/dump/cities15000.zip

  What it keeps:
    - given names: babies born from -Since on, boys and girls added
      together, the -Given most given
    - surnames: the -Family most common in the 2010 census
    - US places: every state, and every city or town of -Town people or more
    - world places: every city of -City people or more, by its name in
      plain letters (GeoNames' asciiname)
  A name of more than one word goes in as its words ("new york": york). Words
  of one letter, a place's words of two ("de", "la"), words a common list
  already has, and the words in left-out.ps1 are skipped. Then it takes the four lists in turn, a word from
  each, so each keeps its own order and none crowds out the others.
  The file is written with LF line endings.

  After it: cargo test -p nightsky-engine.

.EXAMPLE
  pwsh tools/namelist.ps1 -Babies C:\dl\ssa -Surnames C:\dl\census\Names_2010Census.csv -Cities C:\dl\sub-est2025.csv -World C:\dl\geonames\cities15000.txt
#>
param(
    [Parameter(Mandatory)][string]$Babies,
    [Parameter(Mandatory)][string]$Surnames,
    [Parameter(Mandatory)][string]$Cities,
    [Parameter(Mandatory)][string]$World,
    [int]$Since = 1950,
    [int]$Given = 1500,
    [int]$Family = 1000,
    [int]$Town = 100000,
    [int]$City = 500000
)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..')
$engine = Join-Path $repo 'crates\nightsky-engine'
$out = Join-Path $engine 'people-places.txt'
. (Join-Path $PSScriptRoot 'left-out.ps1')

# Words the engine already ranks higher; a name that's also one of them stays
# where it is.
$known = [Collections.Generic.HashSet[string]]::new()
foreach ($file in 'english-10k.txt', 'words.txt', 'names.txt') {
    foreach ($w in [IO.File]::ReadAllText((Join-Path $engine $file)) -split '\s+') { [void]$known.Add($w) }
}

# A name's words, lowercased; only letters a-z and apostrophes, and none
# shorter than $least letters. A possessive loses its 's (Lee's Summit: lee).
function Get-Words([string]$name, [int]$least) {
    foreach ($w in $name.ToLowerInvariant() -split "[^a-z']+") {
        $w = ($w -replace "'s$", '').Trim("'")
        if ($w.Length -ge $least -and $w -cmatch "^[a-z][a-z']*$" -and -not $leftOut.Contains($w) -and -not $known.Contains($w)) { $w }
    }
}

# Names in order, most first, as their words, each word once.
function Get-List([string[]]$names, [int]$least) {
    $seen = [Collections.Generic.HashSet[string]]::new()
    foreach ($n in $names) { foreach ($w in Get-Words $n $least) { if ($seen.Add($w)) { $w } } }
}

# Given names: yobYYYY.txt lines are name,sex,count.
$babyCount = @{}
$years = Get-ChildItem -LiteralPath $Babies -Filter 'yob*.txt' | Where-Object { [int]$_.BaseName.Substring(3) -ge $Since }
if (-not $years) { throw "No yobYYYY.txt from $Since on in $Babies" }
foreach ($file in $years) {
    foreach ($line in [IO.File]::ReadLines($file.FullName)) {
        $f = $line.Split(',')
        $babyCount[$f[0]] = $babyCount[$f[0]] + [long]$f[2]
    }
}
$givenNames = $babyCount.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First $Given | ForEach-Object Key

# Surnames: name,rank,count,... ranked already; the last row, ALL OTHER NAMES,
# is ranked 0.
$surnameRows = Import-Csv -LiteralPath $Surnames | Where-Object { $_.rank -match '^[1-9]\d*$' }
$surnameNames = $surnameRows | Sort-Object { [int]$_.rank } | Select-Object -First $Family | ForEach-Object name

# US places: summary level 040 is a state, 162 a city or town (an incorporated
# place). The name ends in what kind of place it is ("Austin city"); those words
# are common, so they're skipped with the other common words.
$places = Import-Csv -LiteralPath $Cities
$pop = 'POPESTIMATE2025'
if (-not ($places[0].PSObject.Properties.Name -contains $pop)) { throw "No $pop column in $Cities" }
$usNames = $places |
    Where-Object { $_.SUMLEV -eq '040' -or ($_.SUMLEV -eq '162' -and [long]$_.$pop -ge $Town) } |
    Sort-Object { [long]$_.$pop } -Descending | ForEach-Object NAME

# World places: GeoNames is tab-separated; 2 is asciiname, 14 population.
$worldNames = [IO.File]::ReadLines($World) | ForEach-Object {
    $f = $_.Split("`t")
    if ([long]$f[14] -ge $City) { [pscustomobject]@{ Name = $f[2]; Pop = [long]$f[14] } }
} | Sort-Object Pop -Descending | ForEach-Object Name

$lists = @(
    # People's names may be two letters (jo, ty, li, wu); a place's words of two
    # are mostly "de", "la" and "el".
    @(Get-List $givenNames 2), @(Get-List $surnameNames 2), @(Get-List $usNames 3), @(Get-List $worldNames 3)
)
$words = [Collections.Generic.List[string]]::new()
$seen = [Collections.Generic.HashSet[string]]::new()
$most = ($lists | ForEach-Object Count | Measure-Object -Maximum).Maximum
for ($i = 0; $i -lt $most; $i++) {
    foreach ($list in $lists) { if ($i -lt $list.Count -and $seen.Add($list[$i])) { $words.Add($list[$i]) } }
}
if ($words.Count -lt 1000) { throw "Only $($words.Count) words came out; are they the right files?" }
[IO.File]::WriteAllText($out, (($words -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))

# The same row in the notices and in the script that writes them, after the
# english-10k.txt row.
$row = "| people-places.txt: given names from the Social Security Administration's baby names (https://www.ssa.gov/oact/babynames/limits.html); surnames and US city and state populations from the U.S. Census Bureau (https://www.census.gov); world cities from GeoNames (https://www.geonames.org) | SSA and Census data: US government works, public domain. Source: U.S. Census Bureau. GeoNames: CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed: only names kept, lowercased, split into words, ordered by count, some words left out. |"
foreach ($file in 'THIRD-PARTY-NOTICES.md', 'tools\notices.ps1') {
    $path = Join-Path $repo $file
    $text = [IO.File]::ReadAllText($path)
    if ($text -match '(?m)^\| people-places\.txt') {
        $new = [regex]::Replace($text, '(?m)^\| people-places\.txt[^\r\n]*', $row.Replace('$', '$$'))
    } else {
        $new = [regex]::Replace($text, '(?m)^(\| english-10k\.txt[^\r\n]*)(\r?\n)', { param($m) $m.Groups[1].Value + $m.Groups[2].Value + $row + $m.Groups[2].Value })
        if ($new -eq $text) { throw "No english-10k.txt row in $file to put the names row after" }
    }
    [IO.File]::WriteAllText($path, $new, [Text.UTF8Encoding]::new($false))
}
Write-Host ("Wrote {0} words to {1} ({2} given names, {3} surnames, {4} US places, {5} world places before taking turns), and the notices row" -f $words.Count, $out, $lists[0].Count, $lists[1].Count, $lists[2].Count, $lists[3].Count)
