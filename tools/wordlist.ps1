<#
.SYNOPSIS
  Puts a new list of common English words in for typing's suggestions.

.DESCRIPTION
  Typing with the dial ranks its guesses by how common each word is:
  crates/nightsky-engine/english-10k.txt, one lowercase word a line, most common
  first. This turns a word frequency list into that file and writes where it
  came from into the third-party notices.

  The list it's made for is orgtre's google-books-ngram-frequency, English
  1-grams (ngrams/1grams_english.csv): the 10,000 commonest words in English
  books from 2010 to 2019, from the Google Books Ngram corpus v3. Both are
  licensed CC BY 3.0, so Project Night Sky has to credit them, link the licence and say
  what was changed. The notices row below does that.

  What it does to the list:
    - takes the first column, the word, and drops the counts and the header
    - lowercases it, and keeps a word only the first (most common) time
    - keeps only words of letters a-z and apostrophes, starting with a letter
    - leaves out swear words and the like (the list below), as the old list did
    - leaves out old English (thy, hath, unto) and scanning leftovers (ibid)
    - keeps at most -Most words, in the list's own order
  The file is written with LF line endings.

  After it: take the #[ignore] off the_common_words_may_be_sold in
  crates/nightsky-engine/src/typing.rs, say where the list is from in the comment
  above COMMON there, and run cargo test -p nightsky-engine.

.EXAMPLE
  pwsh tools/wordlist.ps1 -Csv C:\path\to\1grams_english.csv
#>
param(
    [Parameter(Mandatory)][string]$Csv,
    [int]$Most = 10000
)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..')
$out = Join-Path $repo 'crates\nightsky-engine\english-10k.txt'

# Swear words, old English and scanning leftovers: $leftOut.
. (Join-Path $PSScriptRoot 'left-out.ps1')
$skip = $leftOut

$seen = [Collections.Generic.HashSet[string]]::new()
$words = [Collections.Generic.List[string]]::new()
$lines = Get-Content -LiteralPath $Csv -Encoding utf8
foreach ($line in $lines | Select-Object -Skip 1) {
    if ($words.Count -ge $Most) { break }
    $word = ($line -split ',')[0].Trim().Trim('"').ToLowerInvariant()
    if ($word -cnotmatch "^[a-z][a-z']*$") { continue }
    if ($skip.Contains($word) -or -not $seen.Add($word)) { continue }
    $words.Add($word)
}
if ($words.Count -lt 5000) { throw "Only $($words.Count) words came out of $Csv; is it the right file?" }
[IO.File]::WriteAllText($out, (($words -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))

# The same row in the notices and in the script that writes them.
$row = "| english-10k.txt, from orgtre's google-books-ngram-frequency (https://github.com/orgtre/google-books-ngram-frequency), from the Google Books Ngram corpus v3 (https://books.google.com/ngrams) | CC BY 3.0 (https://creativecommons.org/licenses/by/3.0/). Changed: counts dropped, lowercased, only words of letters and apostrophes, some words left out. |"
foreach ($file in 'THIRD-PARTY-NOTICES.md', 'tools\notices.ps1') {
    $path = Join-Path $repo $file
    $text = [IO.File]::ReadAllText($path)
    $new = [regex]::Replace($text, '(?m)^\| english-10k\.txt[^\r\n]*', $row.Replace('$', '$$'))
    if ($new -eq $text -and -not $text.Contains($row)) { throw "No english-10k.txt row in $file" }
    [IO.File]::WriteAllText($path, $new, [Text.UTF8Encoding]::new($false))
}
Write-Host "Wrote $($words.Count) words to $out, and the notices row"
