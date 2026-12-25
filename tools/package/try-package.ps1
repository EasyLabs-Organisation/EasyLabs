# Tries out a finished package the way a person would use it: checks the checksum, unpacks the ZIP
# file into a new folder, holds it against the list of its files, makes a project and trains it
# with the programs from the package.
# Runs in Windows PowerShell 5.1 and in PowerShell 7. Needs no network, touches no settings and
# deletes what it made.
#
#   try-package.ps1 -Zip <file>
#
# It does not open the window: easylabs-gui.exe needs a person who looks at it.
# Exit codes: 0 everything works, 1 something does not.
[CmdletBinding()]
param([string]$Zip = '')
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("try-package.ps1: $why"); exit 1 }
if (-not $Zip -or -not (Test-Path -LiteralPath $Zip -PathType Leaf)) { Stop-With "there is no file ""$Zip""" }
$Zip = (Resolve-Path -LiteralPath $Zip).ProviderPath
if ([IO.Path]::GetFileName($Zip) -notmatch '^EasyLabs-(.+)-windows-x86_64\.zip$') { Stop-With 'the name of the file is not that of a package' }
$version = $Matches[1]

$said = ([IO.File]::ReadAllText("$Zip.sha256") -split ' ')[0]
$is = (Get-FileHash -LiteralPath $Zip -Algorithm SHA256).Hash
if ($is -ne $said) { Stop-With "the checksum is $is, the file beside it says $said" }

# Spaces and a letter outside ASCII in the path, as in many user folders.
$place = Join-Path ([IO.Path]::GetTempPath()) ("EasyLabs package $([char]0xE9) " + [guid]::NewGuid().ToString('N').Substring(0, 8))
$home_before = $env:EASYLABS_HOME
try {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($Zip, $place)
    $folder = Join-Path $place 'EasyLabs'
    foreach ($file in 'easylabs-gui.exe', 'easylabs.exe', 'easylabs-worker.exe', 'README.txt', 'LICENSE', 'THIRD-PARTY-LICENSES.txt', 'easylabs-files.json') {
        if (-not (Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) { Stop-With "$file is missing in the package" }
    }
    # An update goes by the list in the package: it names every file, and each is as it says.
    $list = [IO.File]::ReadAllText((Join-Path $folder 'easylabs-files.json')) | ConvertFrom-Json
    if ($list.schema_version -ne 1 -or $list.version -cne $version -or $list.system -cne 'windows-x86_64') { Stop-With 'the list of the files is that of another package' }
    $there = @(Get-ChildItem -LiteralPath $folder -Recurse -File | ForEach-Object { $_.FullName.Substring($folder.Length + 1).Replace('\', '/') } | Where-Object { $_ -cne 'easylabs-files.json' })
    $differ = @(Compare-Object $there @($list.files | ForEach-Object { $_.path }) -CaseSensitive)
    if ($differ.Count) { Stop-With "the list of the files and the package differ in $($differ[0].InputObject)" }
    foreach ($file in $list.files) {
        $path = Join-Path $folder $file.path
        if ((Get-Item -LiteralPath $path).Length -ne $file.bytes -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne $file.sha256) { Stop-With "$($file.path) is not the file of the list" }
    }
    $env:EASYLABS_HOME = Join-Path $place 'settings'
    $project = Join-Path $place 'My first model'
    $easylabs = Join-Path $folder 'easylabs.exe'
    foreach ($program in 'easylabs-gui', 'easylabs', 'easylabs-worker') {
        $told = (& (Join-Path $folder "$program.exe") --version | Out-String).Trim()
        if ($told -cne "$program $version") { Stop-With "$program says ""$told""" }
    }
    foreach ($command in 'new --folder', 'check --project', 'run --project', 'runs --project') {
        $words = $command -split ' '
        "> easylabs $command ""My first model"""
        & $easylabs $words[0] $words[1] $project
        if ($LASTEXITCODE) { Stop-With "easylabs $($words[0]) ended with $LASTEXITCODE" }
    }
    if (@(Get-ChildItem -LiteralPath (Join-Path $project 'runs') -Directory -Filter 'run-*').Count -ne 1) { Stop-With 'the training left no run in the project' }
    "The package works: it made a project and trained it."
} finally {
    $env:EASYLABS_HOME = $home_before
    if (Test-Path -LiteralPath $place) { Remove-Item -LiteralPath $place -Recurse -Force -ErrorAction SilentlyContinue }
}
exit 0
