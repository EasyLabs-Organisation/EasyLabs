# Walks through an update with two whole packages on this computer, the way a person meets it: the
# window of the older version finds the newer one, loads it and puts it in its own place.
# Needs PowerShell 7, no network and no key of the project; touches no settings and deletes what
# it made.
#
#   pwsh tools\package\try-update.ps1 -From <ZIP file> -To <ZIP file> [-Cut]
#
# Both files come from "package.ps1 -ForTrial" (docs/building.md, "Trying out an update"): their
# window takes releases from a server on this computer. This script makes a key for this walk
# alone, signs the newer package with it, is that server, unpacks the older package and opens its
# window. The clicks are yours: "Check for updates" in the menu "View", then "Update now".
#
#   -Cut  ends EasyLabs in the middle of the exchange, as when the power goes, and opens it again:
#         the older version has to be back and says what happened.
#
# Exit codes: 0 everything works, 1 something does not.
[CmdletBinding()]
param([string]$From = '', [string]$To = '', [switch]$Cut)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("try-update.ps1: $why"); exit 1 }
if ($PSVersionTable.PSVersion.Major -lt 7) { Stop-With 'start it with PowerShell 7: pwsh tools\package\try-update.ps1' }

function Get-VersionOf([string]$zip) {
    if (-not $zip -or -not (Test-Path -LiteralPath $zip -PathType Leaf)) { Stop-With "there is no file ""$zip""" }
    if ([IO.Path]::GetFileName($zip) -notmatch '^EasyLabs-(.+)-windows-x86_64\.zip$') { Stop-With "the name of $zip is not that of a package" }
    return $Matches[1]
}
$old = Get-VersionOf $From
$new = Get-VersionOf $To
if ($old -ceq $new) { Stop-With 'both files are the same version' }

# What a folder holds: every file with its checksum, without what an update keeps for itself.
function Read-Folder([string]$folder) {
    $files = @{}
    foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -File) {
        $path = $file.FullName.Substring($folder.Length + 1).Replace('\', '/')
        if (-not $path.StartsWith('easylabs-update/')) { $files[$path] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash }
    }
    return $files
}
function Test-Same([hashtable]$one, [hashtable]$other) {
    if ($one.Count -ne $other.Count) { return $false }
    foreach ($path in $one.Keys) { if ($one[$path] -ne $other[$path]) { return $false } }
    return $true
}
# Waits until $done says yes, for $seconds at the most, and says whether it did.
function Wait-Until([int]$seconds, [scriptblock]$done) {
    $until = [DateTime]::UtcNow.AddSeconds($seconds)
    while (-not (& $done)) {
        if ([DateTime]::UtcNow -gt $until) { return $false }
        Start-Sleep -Milliseconds 100
    }
    return $true
}

# Spaces and a letter outside ASCII in the path, as in many user folders.
$place = Join-Path ([IO.Path]::GetTempPath()) ("EasyLabs update $([char]0xE9) " + [guid]::NewGuid().ToString('N').Substring(0, 8))
$folder = Join-Path $place 'EasyLabs'
$before = $env:EASYLABS_HOME, $env:EASYLABS_LOCAL_RELEASES
$listener = $null
$server = $null
# The windows of this walk: programs of its own folder, and nobody else's.
function Get-Windows { Get-Process -Name 'easylabs-gui' -ErrorAction Ignore | Where-Object { $_.Path -and $_.Path.StartsWith($place, [StringComparison]::OrdinalIgnoreCase) } }
# Waits until all of them are closed. The last thing one does may be to open another.
function Wait-ForWindows { do { Get-Windows | ForEach-Object { $_.WaitForExit() }; Start-Sleep -Milliseconds 500 } while (@(Get-Windows).Count) }
try {
    # --- The two versions ----------------------------------------------------------------------
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path -LiteralPath $From).ProviderPath, $place)
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path -LiteralPath $To).ProviderPath, (Join-Path $place 'as it has to be'))
    $older = Read-Folder $folder
    $newer = Read-Folder (Join-Path $place 'as it has to be\EasyLabs')

    # --- The release: signed as every other one, with a key of its own --------------------------
    $release = Join-Path $place 'release'
    [void](New-Item -ItemType Directory -Path $release)
    $zip = Join-Path $release ([IO.Path]::GetFileName($To))
    Copy-Item -LiteralPath $To -Destination $zip
    $keys = Join-Path $place 'keys'
    $passwords = 1, 2 | ForEach-Object { ConvertTo-SecureString ([guid]::NewGuid().ToString()) -AsPlainText -Force }
    & (Join-Path $PSScriptRoot 'new-update-keys.ps1') -Out $keys -MainPassword $passwords[0] -SparePassword $passwords[1] | Out-Null
    if ($LASTEXITCODE) { Stop-With 'there is no key to sign with, see above' }
    if ([IO.File]::ReadAllText((Join-Path $keys 'public-keys.txt')) -notmatch 'MAIN_KEY: &str = "([0-9a-f]{128})"') { Stop-With 'the public key is not where it was expected' }
    $key = $Matches[1]
    $told = "## What is new`n- This version came with one click.`n"
    $changes = Join-Path $place 'changes.txt'
    [IO.File]::WriteAllText($changes, $told)
    & (Join-Path $PSScriptRoot 'sign-release.ps1') -Version $new -Zip $zip -Changes $changes -Key (Join-Path $keys 'easylabs-main-key.pem') -Password $passwords[0] | Out-Null
    if ($LASTEXITCODE) { Stop-With 'the newer package was not signed, see above' }

    # --- The server: it answers for the three hosts GitHub has a release on -----------------------
    $list = @{ tag_name = "v$new"; name = "EasyLabs $new"; draft = $false; prerelease = $new.Contains('-'); published_at = '2026-01-01T00:00:00Z'; body = $told } | ConvertTo-Json -AsArray
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $server = Start-ThreadJob -ArgumentList $listener, $list, $release -ScriptBlock {
        param($listener, $list, $release)
        while ($true) {
            $client = $listener.AcceptTcpClient()
            $body = $null
            try {
                $stream = $client.GetStream()
                $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::ASCII, $false, 1024, $true)
                $path = ($reader.ReadLine() -split ' ')[1]
                while ($reader.ReadLine()) { }
                $name = ($path -split '/')[-1]
                $file = Join-Path $release $name
                $status = '200 OK'
                $where = ''
                if ($path.StartsWith('/api.releases.example/')) { $body = [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes($list)) }
                elseif (-not (Test-Path -LiteralPath $file -PathType Leaf)) { $status = '404 Not Found'; $body = [IO.MemoryStream]::new() }
                elseif ($path.StartsWith('/releases.example/')) { $status = '302 Found'; $where = "Location: https://files.githubusercontent.com/$name`r`n"; $body = [IO.MemoryStream]::new() }
                else { $body = [IO.File]::OpenRead($file) }
                $head = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`n${where}Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
                $stream.Write($head, 0, $head.Length)
                $body.CopyTo($stream)
                $stream.Flush()
            } catch { "note: $_" } finally { if ($body) { $body.Dispose() }; $client.Dispose() }
        }
    }

    # --- The walk --------------------------------------------------------------------------------
    $env:EASYLABS_HOME = Join-Path $place 'settings'
    $env:EASYLABS_LOCAL_RELEASES = "$($listener.LocalEndpoint.Port) $key"
    $window = Join-Path $folder 'easylabs-gui.exe'
    $journal = Join-Path $folder 'easylabs-update\journal.json'
    $back = Join-Path $folder 'easylabs-update\back.json'
    $isOver = { @(Get-Windows).Count -and -not (Test-Path -LiteralPath $journal) -and -not (Test-Path -LiteralPath $back) }
    "EasyLabs $old opens now, as on its first day. Answer its questions, choose ""Check for updates"" in the menu ""View"", then click ""Update now""."
    $first = Start-Process -FilePath $window -PassThru
    if ($Cut) {
        # The journal is there from the first file on until the new window is open.
        while (-not (Test-Path -LiteralPath $journal)) { if ($first.HasExited) { Stop-With 'the window was closed without an update' }; Start-Sleep -Milliseconds 1 }
        $first.Kill()
        $first.WaitForExit()
        Get-Windows | ForEach-Object { $_.Kill(); $_.WaitForExit() }
        if (-not (Test-Path -LiteralPath $journal) -or (Test-Path -LiteralPath (Join-Path $folder 'easylabs-update\opened'))) { Stop-With 'the exchange was over before it could be cut short; start this script again' }
        "EasyLabs was ended in the middle of the exchange. It opens again now."
        Start-Process -FilePath $window
        if (-not (Wait-Until 120 $isOver)) { Stop-With 'EasyLabs did not bring its files in order' }
        $wanted = $older
        "Look at the window: it has to say that an update was cut short and that you still have $old. Then close it."
    } else {
        $first.WaitForExit()
        # The new window opened before the old program ended, or the old one opened again.
        if (-not (Wait-Until 30 { @(Get-Windows).Count })) { Stop-With 'the window was closed without an update' }
        if (-not (Wait-Until 120 $isOver)) { Stop-With 'the exchange did not come to its end' }
        $wanted = $newer
        "Look at the window: it has to say that you have EasyLabs $new now. Then close it."
    }
    Wait-ForWindows

    # --- What is there now ------------------------------------------------------------------------
    if (-not (Test-Same (Read-Folder $folder) $wanted)) { Stop-With "the folder is not the one of $(if ($Cut) { $old } else { $new }). $(if (Test-Same (Read-Folder $folder) $older) { 'The older version is still there, whole.' })" }
    $easylabs = Join-Path $folder 'easylabs.exe'
    $says = (& $easylabs --version | Out-String).Trim()
    if ($says -ne "easylabs $(if ($Cut) { $old } else { $new })") { Stop-With "the command line says ""$says""" }
    $project = Join-Path $place 'My first model'
    & $easylabs new --folder $project | Out-Null
    if ($LASTEXITCODE) { Stop-With "easylabs new ended with $LASTEXITCODE" }
    # Every command first removes what an update has left. The system may hold the file of a
    # program for a moment after its end.
    $isTidy = { & $easylabs check --project $project | Out-Null; -not @(Get-ChildItem -LiteralPath (Join-Path $folder 'easylabs-update') | Where-Object { $_.Name -ne 'use.lock' }).Count }
    if (-not (Wait-Until 30 $isTidy)) { Stop-With 'something of the update is left in the folder easylabs-update' }
    if ($Cut) { "The older version is back, whole, after an update that was cut short." } else { "The update works: $old became $new, file by file." }
} finally {
    $env:EASYLABS_HOME, $env:EASYLABS_LOCAL_RELEASES = $before
    if ($listener) { $listener.Stop() }
    if ($server) { Stop-Job $server; Remove-Job $server -Force }
    Get-Windows | ForEach-Object { $_.Kill(); $_.WaitForExit() }
    if (Test-Path -LiteralPath $place) { Remove-Item -LiteralPath $place -Recurse -Force -ErrorAction SilentlyContinue }
}
exit 0
