# Puts a release build of EasyLabs together for people who do not build it themselves: one
# folder with everything that belongs together and a list of its files, a ZIP file of it and the
# checksum of that file.
# Builds nothing, needs no network and replaces nothing.
# Runs in Windows PowerShell 5.1 and in PowerShell 7.
#
#   package.ps1 [-LinuxWorker <file>] [-Out <folder>] [-ForTrial]
#
# Example: powershell -NoProfile -ExecutionPolicy Bypass -File tools\package\package.ps1
#
# Needed before, both as docs/building.md describes: the release build of the three programs,
# started through tools\cap\cargo.ps1 so that they carry no local paths, and the licence bundle.
#
#   -LinuxWorker  easylabs-worker built for Linux (x86_64). Runs on another machine need it;
#                 without it the package works for this computer only, and its README says so.
#   -Out          where the result goes (default: target\package). The folder and the ZIP file
#                 of this version must not be there yet.
#   -ForTrial     a package to walk through an update with (try-update.ps1): its window takes
#                 releases from this computer. It goes to target\package-trial and to nobody else.
#
# Exit codes: 0 done, 1 something is missing or does not fit.
[CmdletBinding()]
param([string]$LinuxWorker = '', [string]$Out = '', [switch]$ForTrial)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("package.ps1: $why"); exit 1 }

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $Out) { $Out = Join-Path $root $(if ($ForTrial) { 'target\package-trial' } else { 'target\package' }) }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$manifest = [IO.File]::ReadAllText((Join-Path $root 'Cargo.toml'))
if ($manifest -notmatch '(?s)\[workspace\.package\]\s+version = "([0-9A-Za-z.+-]+)"') { Stop-With 'Cargo.toml names no version' }
$version = $Matches[1]
$name = "EasyLabs-$version-windows-x86_64"
$folder = Join-Path $Out $name
$zip = "$folder.zip"
foreach ($made in $folder, $zip) { if (Test-Path -LiteralPath $made) { Stop-With "$made is there already; move it away first" } }

# --- What goes in, checked before anything is written ----------------------------------------
function Read-Start([string]$file, [int]$count) {
    $stream = [IO.File]::OpenRead($file)
    try { $bytes = New-Object byte[] $count; $read = $stream.Read($bytes, 0, $count); if ($read -lt $count) { return (New-Object byte[] $count) }; return $bytes } finally { $stream.Dispose() }
}
$utf8 = New-Object Text.UTF8Encoding($false)
$latin1 = [Text.Encoding]::GetEncoding(28591)
# A plain `cargo build` leaves the paths of the sources of the dependencies in a program, and with
# them the name of whoever built it: the usual folders of cargo and rustup on any computer, and
# the folders of this one wherever they are.
$paths = @('[\\/]\.(?:cargo[\\/]{1,2}registry|rustup[\\/]{1,2}toolchains)[\\/]')
foreach ($path in $env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME) {
    if (-not $path) { continue }
    $steps = $latin1.GetString($utf8.GetBytes($path)).TrimEnd('\', '/') -split '[\\/]+' | ForEach-Object { [regex]::Escape($_) }
    $paths += ($steps -join '[\\/]{1,2}') + '[\\/]'
}
$paths = "(?:$($paths -join '|'))[\x21-\x7E]{0,60}"
# Searched with -cmatch: PowerShell 7 shows a text that is handed to a .NET method to the virus
# scanner first, and with a whole program that takes long.
function Read-Program([string]$file, [string]$how) {
    $text = $latin1.GetString([IO.File]::ReadAllBytes($file))
    if ($text -cmatch $paths) { Stop-With "$file holds paths of the computer it was built on ($($Matches[0])); build it $how, see docs/building.md" }
    return $text
}
$programs = 'easylabs-gui.exe', 'easylabs.exe', 'easylabs-worker.exe'
$release = Join-Path $root 'target\release'
foreach ($program in $programs) {
    $file = Join-Path $release $program
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { Stop-With "target\release\$program is missing; make the release build first" }
    $start = Read-Start $file 2
    if ($start[0] -ne 0x4D -or $start[1] -ne 0x5A) { Stop-With "$program is no program for Windows" }
    $text = Read-Program $file 'through tools\cap\cargo.ps1'
    if ($program -ne 'easylabs-gui.exe') { continue }
    # A window that takes releases from this computer names the variable for that.
    $isForTrial = $text -cmatch 'EASYLABS_LOCAL_RELEASES'
    if ($isForTrial -and -not $ForTrial) { Stop-With "$program is built to try out an update and would take releases from anybody; make the release build again without --features" }
    if ($ForTrial -and -not $isForTrial) { Stop-With "$program takes releases from the page of the project only; build it as docs/building.md says, `"Trying out an update`"" }
}
# Each of them: a program that an earlier build left there would go in with the new ones, and an
# update asks every program before it uses a package. PowerShell waits for a program with a window
# only while it reads what that says.
foreach ($program in $programs) {
    $told = (& (Join-Path $release $program) --version | Out-String).Trim()
    if ($told -cne "$([IO.Path]::GetFileNameWithoutExtension($program)) $version") { Stop-With "$program says ""$told"", Cargo.toml says $version; build again" }
}
$bundle = Join-Path $root 'target\licence-bundle\THIRD-PARTY-LICENSES.txt'
if (-not (Test-Path -LiteralPath $bundle -PathType Leaf)) { Stop-With 'the licence bundle is missing (docs/building.md, "The licence bundle")' }
$lock = (Get-Item -LiteralPath (Join-Path $root 'Cargo.lock')).LastWriteTimeUtc
if ((Get-Item -LiteralPath $bundle).LastWriteTimeUtc -lt $lock) { Stop-With 'the licence bundle is older than Cargo.lock; make it again' }
if ($LinuxWorker) {
    if (-not (Test-Path -LiteralPath $LinuxWorker -PathType Leaf)) { Stop-With "$LinuxWorker is missing" }
    # An ELF file for x86_64: its magic number, 64 bits, and machine 0x3E.
    $start = Read-Start $LinuxWorker 20
    $elf = $start[0] -eq 0x7F -and $start[1] -eq 0x45 -and $start[2] -eq 0x4C -and $start[3] -eq 0x46
    if (-not $elf -or $start[4] -ne 2 -or $start[18] -ne 0x3E) { Stop-With "$LinuxWorker is no program for Linux on x86_64" }
    $text = Read-Program $LinuxWorker 'with tools/package/linux-worker.sh'
    # It starts only where the C library is as new as the newest one it asks for. README.txt
    # promises that glibc 2.28 is enough.
    if ($text -cmatch 'GLIBC_2\.(29|[3-9][0-9]|[1-9][0-9]{2})(?![0-9])') { Stop-With "$LinuxWorker needs glibc 2.$($Matches[1]) and starts on no older system; build it on one with glibc 2.28, see docs/building.md" }
}
$symbol = Join-Path $root 'crates\easylabs-gui\symbol\easylabs.ico'
if (-not (Test-Path -LiteralPath $symbol -PathType Leaf)) { Stop-With "$symbol is missing" }
$fonts = Join-Path $root 'assets\fonts'
foreach ($line in [IO.File]::ReadAllLines((Join-Path $fonts 'SHA256SUMS'), $utf8)) {
    if ($line -notmatch '^([0-9a-f]{64}) [ *](.+)$') { continue }
    $sum = $Matches[1]; $font = $Matches[2]
    if ((Get-FileHash -LiteralPath (Join-Path $fonts $font) -Algorithm SHA256).Hash -ne $sum) { Stop-With "the font $font is not the one of assets\fonts\SHA256SUMS" }
}

# --- The folder ------------------------------------------------------------------------------
[void](New-Item -ItemType Directory -Force -Path $folder)
foreach ($program in $programs) { Copy-Item -LiteralPath (Join-Path $release $program) -Destination $folder }
# The window sets its symbol itself; the Explorer and shortcuts look for it in the program.
& (Join-Path $PSScriptRoot 'set-symbol.ps1') -Program (Join-Path $folder 'easylabs-gui.exe') -Symbol $symbol
if ($LASTEXITCODE) { Stop-With 'easylabs-gui.exe got no symbol' }
Copy-Item -LiteralPath (Join-Path $root 'LICENSE'), $bundle -Destination $folder
[void](New-Item -ItemType Directory -Path (Join-Path $folder 'assets'))
Copy-Item -LiteralPath $fonts -Destination (Join-Path $folder 'assets') -Recurse
if ($LinuxWorker) {
    $remote = Join-Path $folder 'remote\linux-x86_64'
    [void](New-Item -ItemType Directory -Path $remote)
    Copy-Item -LiteralPath $LinuxWorker -Destination (Join-Path $remote 'easylabs-worker')
}
# A line that starts with [with-linux] or [without-linux] stays only where it holds.
$drop = if ($LinuxWorker) { '[without-linux]' } else { '[with-linux]' }
$lines = foreach ($line in [IO.File]::ReadAllLines((Join-Path $PSScriptRoot 'README.txt'), $utf8)) {
    if ($line.StartsWith($drop)) { continue }
    ($line -replace '^\[with(out)?-linux\]', '').Replace('{version}', $version)
}
[IO.File]::WriteAllText((Join-Path $folder 'README.txt'), (($lines -join "`r`n") + "`r`n"), (New-Object Text.UTF8Encoding($true)))

# --- The list of its files --------------------------------------------------------------------
# An update of EasyLabs replaces the files of this list and no others, and sees by the checksums
# which of them somebody changed (crates/easylabs-update/src/package.rs reads it).
$listed = foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -File | Sort-Object FullName) {
    $path = $file.FullName.Substring($folder.Length + 1).Replace('\', '/')
    if ($path -notmatch '^[0-9A-Za-z_+.-]+(/[0-9A-Za-z_+.-]+)*$') { Stop-With "$path is a name EasyLabs would not take from a package" }
    '    { "path": "{0}", "bytes": {1}, "sha256": "{2}" }'.Replace('{0}', $path).Replace('{1}', "$($file.Length)").Replace('{2}', (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant())
}
$list = "{`n  ""schema_version"": 1,`n  ""version"": ""$version"",`n  ""system"": ""windows-x86_64"",`n  ""files"": [`n$($listed -join ",`n")`n  ]`n}`n"
[IO.File]::WriteAllText((Join-Path $folder 'easylabs-files.json'), $list, $utf8)

# --- The ZIP file ----------------------------------------------------------------------------
# The folder in it is called EasyLabs in every version: whoever unpacks a newer one over it
# keeps the shortcuts to the programs. Written entry by entry: older versions of .NET put
# backslashes into the names.
Add-Type -AssemblyName System.IO.Compression
$stream = [IO.File]::Open($zip, [IO.FileMode]::CreateNew)
try {
    $archive = New-Object IO.Compression.ZipArchive($stream, [IO.Compression.ZipArchiveMode]::Create, $false, $utf8)
    try {
        foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -File | Sort-Object FullName) {
            $entry = $archive.CreateEntry('EasyLabs/' + $file.FullName.Substring($folder.Length + 1).Replace('\', '/'), [IO.Compression.CompressionLevel]::Optimal)
            $entry.LastWriteTime = New-Object DateTimeOffset($file.LastWriteTime)
            $from = [IO.File]::OpenRead($file.FullName)
            try { $to = $entry.Open(); try { $from.CopyTo($to) } finally { $to.Dispose() } } finally { $from.Dispose() }
        }
    } finally { $archive.Dispose() }
} finally { $stream.Dispose() }
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$zip.sha256", "$hash *$name.zip`n", $utf8)

Get-ChildItem -LiteralPath $folder -Recurse -File | ForEach-Object { '{0,14:N0}  {1}' -f $_.Length, $_.FullName.Substring($folder.Length + 1) }
"$zip"
"SHA-256 $hash"
exit 0
