# Checks whether this state of the source can become a release, and takes the notes for it out
# of CHANGELOG.md. Builds nothing, needs no network and changes nothing in the source.
# Runs in Windows PowerShell 5.1 and in PowerShell 7.
#
#   check-release.ps1 [-Final] [-Notes <file>] [-Rehearse]
#
#   -Final  not a pre-release. A pre-release needs a version with a suffix, such as
#           0.1.0-alpha.1, and a final release one without: EasyLabs tells only those about
#           pre-releases whose own version has a suffix.
#   -Notes  the file the notes go to
#   -Rehearse  a try, so what comes in only for a release may be missing: the day in CHANGELOG.md
#           and the public keys. The address the check for a newer version asks may be a
#           placeholder or another project.
#
# Exit codes: 0 done, 1 something does not fit. Where GITHUB_OUTPUT is set, the version goes there.
[CmdletBinding()]
param([switch]$Final, [string]$Notes = '', [switch]$Rehearse)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$utf8 = New-Object Text.UTF8Encoding($false)
$wrong = @()
function Read-Text([string]$name) { [IO.File]::ReadAllText((Join-Path $root $name), $utf8) }

if ((Read-Text 'Cargo.toml') -notmatch '(?s)\[workspace\.package\]\s+version = "([^"]+)"') { [Console]::Error.WriteLine('check-release.ps1: Cargo.toml names no version'); exit 1 }
$version = $Matches[1]
if ($version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$') { $wrong += "$version is no version of the form 1.2.3 or 1.2.3-alpha.1" }
if ($version.Contains('-')) { if ($Final) { $wrong += "$version has a suffix, so it can only be a pre-release" } }
elseif (-not $Final) { $wrong += "$version has no suffix; a pre-release needs one, such as $version-alpha.1" }

# --- Every place that names the version ------------------------------------------------------
$named = "(?<![\w.-])$([regex]::Escape($version))(?![\w-]|\.\w)"
foreach ($place in 'README.md', 'README.de.md', 'docs/status.md', 'CITATION.cff', '.github/ISSUE_TEMPLATE/bug_report.yml') {
    if ((Read-Text $place) -notmatch $named) { $wrong += "$place does not name the version $version" }
}
foreach ($entry in [regex]::Matches((Read-Text 'Cargo.lock'), 'name = "(easylabs-[^"]+)"\r?\nversion = "([^"]+)"')) {
    if ($entry.Groups[2].Value -ne $version) { $wrong += "Cargo.lock has $($entry.Groups[1].Value) $($entry.Groups[2].Value)" }
}

# --- Where the check for a newer version asks -------------------------------------------------
# A program that is out asks this address for good: with a wrong one it never tells of a newer version.
$source = 'crates/easylabs-update/src/source.rs'
$address = if ((Read-Text $source) -match '(?m)^pub const RELEASES_URL: &str = "([^"]*)";') { $Matches[1] } else { '' }
if (-not $Rehearse) {
    if ($address -notmatch '^https://api\.github\.com/repos/([\w.-]+/[\w.-]+)/releases$') { $wrong += "RELEASES_URL in $source is ""$address"", not the list of releases of a project on GitHub" }
    elseif ($env:GITHUB_REPOSITORY -and $Matches[1] -ne $env:GITHUB_REPOSITORY) { $wrong += "RELEASES_URL in $source names the project $($Matches[1]), but this release is one of $env:GITHUB_REPOSITORY" }
}

# --- Whose signature counts --------------------------------------------------------------------
# A program knows the keys of its own source for good: without both it takes no newer version for ours.
$keys = 'crates/easylabs-update/src/keys.rs'
$keyless = ''
if ([regex]::Matches((Read-Text $keys), '(?m)^const (MAIN|SPARE)_KEY: &str = "[0-9a-f]{128}";').Count -ne 2) {
    $keyless = "$keys does not hold both public keys, so nobody will get from $version to a later version with one click. The owner makes the keys once with tools/package/new-update-keys.ps1"
    if (-not $Rehearse) { $wrong += $keyless }
}

# --- What an update looks for in a package -----------------------------------------------------
# EasyLabs takes only the package for its own system, and only with the list of the files in it. So
# every system its source knows has a script that packs for that system and writes the list.
$systems = 'crates/easylabs-update/src/system.rs'
$scripts = @{ 'windows-x86_64' = 'package.ps1'; 'linux-x86_64' = 'package.sh'; 'macos-arm64' = 'package-macos.sh' }
$known = @([regex]::Matches((Read-Text $systems), '(?m)^ +name: "([^"]+)",') | ForEach-Object { $_.Groups[1].Value })
foreach ($system in @($known) + @($scripts.Keys) | Sort-Object -Unique) {
    if ($known -cnotcontains $system -or -not $scripts.ContainsKey($system)) { $wrong += "$systems and the scripts of tools/package do not agree on whether there is a package for $system"; continue }
    $script = Read-Text "tools/package/$($scripts[$system])"
    # The system stands in the name of the package and once more in the list.
    $listed = "(?:""\`$version"" |""""system"""": """")$([regex]::Escape($system))(?![\w-])"
    if (-not $script.Contains("EasyLabs-`$version-$system") -or -not $script.Contains('easylabs-files.json') -or $script -cnotmatch $listed) {
        $wrong += "tools/package/$($scripts[$system]) does not make a package for $system with the list of its files, so nobody would get to $version with one click there"
    }
}

# --- The notes -------------------------------------------------------------------------------
$lines = (Read-Text 'CHANGELOG.md') -split "\r?\n"
$from = -1
for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i] -match "^## $([regex]::Escape($version))(\s|$)") { $from = $i; break } }
if ($from -lt 0) { $wrong += "CHANGELOG.md has no part for $version" }
elseif (-not $Rehearse -and $lines[$from] -notmatch '\(\d{4}-\d{2}-\d{2}\)$') { $wrong += "the part for $version in CHANGELOG.md names no day; its heading has to be: ## $version ($([DateTime]::UtcNow.ToString('yyyy-MM-dd')))" }
else {
    $to = $from + 1
    while ($to -lt $lines.Count -and $lines[$to] -notmatch '^## ') { $to++ }
    # The page of a release shows every line break of its notes: an entry goes there as one line.
    $entries = New-Object Collections.Generic.List[string]
    foreach ($line in ($lines | Select-Object -Skip ($from + 1) -First ($to - $from - 1))) {
        $last = if ($entries.Count) { $entries[$entries.Count - 1] } else { '' }
        if (-not $line.Trim() -or -not $last -or $last.StartsWith('#') -or $line -match '^\s*(#|>|\||[-*+] |\d+\. )') { $entries.Add($line.TrimEnd()) }
        else { $entries[$entries.Count - 1] = "$last $($line.Trim())" }
    }
    $text = ($entries -join "`n").Trim()
    if (-not $text) { $wrong += "the part for $version in CHANGELOG.md is empty" }
}
if ($wrong.Count) { foreach ($one in $wrong) { [Console]::Error.WriteLine("check-release.ps1: $one") }; exit 1 }

if ($Notes) { [IO.File]::WriteAllText($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Notes), "$text`n", $utf8) }
if ($env:GITHUB_OUTPUT) { [IO.File]::AppendAllText($env:GITHUB_OUTPUT, "version=$version`n", $utf8) }
"EasyLabs $version can become a $(if ($Final) { 'release' } else { 'pre-release' })."
if ($keyless) { "$(if ($env:GITHUB_ACTIONS) { '::warning::' } else { 'Note: ' })$keyless." }
exit 0
