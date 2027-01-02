#Requires -Version 7
<#
.SYNOPSIS
    Prints the CHANGELOG.md section for one version, formatted as GitHub release notes.
.DESCRIPTION
    Follows the layout of the v0.1.0 release: top-level headings over the lists of changes,
    then a rule and a "Full Changelog" link taken from the version's link reference.
    GitHub renders every newline in release notes as a line break,
    so lines wrapped in the source are joined back into one line per paragraph or list item.
    Fails if the version has no section, the section is empty, or the link reference is missing.
.EXAMPLE
    ./.github/scripts/release-notes.ps1 -Version 0.1.1
#>
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Path = (Join-Path $PSScriptRoot '..\..\CHANGELOG.md')
)
$ErrorActionPreference = 'Stop'

$lines = Get-Content $Path
$heading = "## [$Version]"
$start = [Array]::FindIndex($lines, [Predicate[string]] { param($l) $l.StartsWith($heading) })
if ($start -lt 0) { throw "CHANGELOG.md has no '$heading' section" }

$out = [System.Collections.Generic.List[string]]::new()
$inFence = $false
foreach ($line in $lines[($start + 1)..($lines.Count - 1)]) {
    if ($line -match '^## |^\[[^\]]+\]: ') { break }
    if ($line -match '^\s*```') { $inFence = -not $inFence }
    $trimmed = $line.Trim()
    $prev = if ($out.Count) { $out[-1] } else { '' }
    $startsBlock = $trimmed -match '^(#|[-*+] |\d+\. |\||>|```)'
    $isContinuation = -not $inFence -and $trimmed -and -not $startsBlock -and
        $prev.Trim() -and $prev -notmatch '^\s*#' -and -not $prev.EndsWith('\')
    if ($isContinuation) {
        $out[-1] = "$prev $trimmed"
    } elseif (-not $inFence -and $line -match '^#{2,} (.*)') {
        $out.Add("# $($Matches[1].TrimEnd())")
    } else {
        $out.Add($line.TrimEnd())
    }
}

$notes = ($out -join "`n").Trim()
if (-not $notes) { throw "CHANGELOG.md section '$heading' is empty" }

$link = $lines | Where-Object { $_.StartsWith("[$Version]: ") } | Select-Object -First 1
if (-not $link) { throw "CHANGELOG.md has no '[$Version]: <url>' link reference" }
$url = $link.Substring("[$Version]: ".Length).Trim()

"$notes`n`n---`n**Full Changelog**: $url"
