# Signs a release, so that EasyLabs takes it for ours and can update itself to it. Done by the
# owner of the project, on their own computer, after the release workflow has made its draft and
# before "Publish release" is pressed. Needs PowerShell 7.4 or newer and GitHub CLI (gh), logged in.
#
#   pwsh tools\package\sign-release.ps1 -Version 0.1.0-alpha.3 [-Key <file>]
#
# It fetches the packages of the draft for Windows, Linux and macOS, checks that the release
# workflow of this repository built each of them on a computer of GitHub, from the very state of the
# source that lies on this computer, shows version, sizes and changes, and asks once. Then it writes
# the signed text of every package and adds them to the draft together: if one package is missing or
# does not fit, none is signed. Nothing is published.
#
#   -Version  the version of the draft, as in Cargo.toml
#   -Key      the file of the key (default: easylabs-main-key.pem in "EasyLabs keys" in the home
#             folder of this account). The spare key signs only when the main key is lost, and then
#             for good (docs/building.md).
#   -Package  signs this package instead of those of a draft and leaves the signed text beside it:
#             to try the way out. Asks no server and adds nothing to a draft.
#   -Changes  with -Package: a text file with what changed (default: the part of CHANGELOG.md)
#   -Yes      does not ask once more
#
# Exit codes: 0 done, 1 nothing was signed.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Version, [string]$Key = '', [Alias('Zip')][string]$Package = '', [string]$Changes = '', [switch]$Yes, [securestring]$Password)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("sign-release.ps1: $why"); exit 1 }
$runs = $PSVersionTable.PSVersion
if ($runs.Major -lt 7 -or ($runs.Major -eq 7 -and $runs.Minor -lt 4)) { Stop-With 'start it with PowerShell 7.4 or newer: pwsh tools\package\sign-release.ps1' }
if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') { Stop-With """$Version"" is no version, such as 0.1.0-alpha.3" }
if ($Changes -and -not $Package) { Stop-With '-Changes goes with -Package; the changes of a release are those of CHANGELOG.md' }
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$utf8 = [Text.UTF8Encoding]::new($false)
# What a release consists of: a package for each system, under the name EasyLabs looks for there
# (crates/easylabs-update/src/system.rs).
$packages = @(foreach ($end in 'windows-x86_64.zip', 'linux-x86_64.tar.gz', 'macos-arm64.dmg') {
    [pscustomobject]@{ Name = "EasyLabs-$Version-$end"; System = ($end -split '\.')[0]; File = ''; Text = [byte[]]@(); Signature = [byte[]]@() }
})
if (-not $Key) { $Key = Join-Path $HOME 'EasyLabs keys' 'easylabs-main-key.pem' }
$Key = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Key)
if (-not (Test-Path -LiteralPath $Key -PathType Leaf)) { Stop-With "there is no key at $Key; name its file with -Key" }

# What the package $file says in the list of its files, or nothing if it has none.
Add-Type -AssemblyName System.IO.Compression, System.Formats.Tar
function Read-List([string]$file) {
    $list = 'EasyLabs/easylabs-files.json'
    $packed = [IO.File]::OpenRead($file)
    try {
        if ($file.EndsWith('.zip')) {
            $archive = [IO.Compression.ZipArchive]::new($packed)
            $entry = $archive.GetEntry($list)
            if ($entry) { return [IO.StreamReader]::new($entry.Open()).ReadToEnd() | ConvertFrom-Json }
            return
        }
        $archive = [Formats.Tar.TarReader]::new([IO.Compression.GZipStream]::new($packed, [IO.Compression.CompressionMode]::Decompress))
        while ($entry = $archive.GetNextEntry()) {
            if ($entry.Name -ceq $list -and $entry.DataStream) { return [IO.StreamReader]::new($entry.DataStream).ReadToEnd() | ConvertFrom-Json }
        }
    } finally { $packed.Dispose() }
}

$place = Join-Path ([IO.Path]::GetTempPath()) ('easylabs-sign-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
[void](New-Item -ItemType Directory -Path $place)
try {
    # --- The packages ------------------------------------------------------------------------
    $draft = -not $Package
    if (-not $draft) {
        if (-not (Test-Path -LiteralPath $Package -PathType Leaf)) { Stop-With "there is no file ""$Package""" }
        $Package = (Resolve-Path -LiteralPath $Package).ProviderPath
        $called = [IO.Path]::GetFileName($Package)
        $packages = @($packages | Where-Object { $_.Name -ceq $called })
        if (-not $packages.Count) { Stop-With "the file is called $called; that is no package of $Version" }
        $packages[0].File = $Package
    } else {
        if (-not (Get-Command gh -ErrorAction Ignore)) { Stop-With 'GitHub CLI (gh) is missing: https://cli.github.com' }
        Push-Location $root
        try {
            # A git that fails says nothing about changes, which is no word that there are none.
            $changed = git status --porcelain --untracked-files=no
            if ($LASTEXITCODE) { Stop-With 'git does not say whether the source on this computer has changes, see above' }
            if ($changed) { Stop-With 'the source on this computer has changes that are in no commit' }
            $commit = (git rev-parse HEAD | Out-String).Trim()
            if ($LASTEXITCODE -or $commit -notmatch '^[0-9a-f]{40}$') { Stop-With 'git names no commit of the source on this computer' }
            $repository = (gh repo view --json nameWithOwner --jq .nameWithOwner | Out-String).Trim()
            if ($LASTEXITCODE -or -not $repository) { Stop-With 'GitHub CLI names no repository; is it logged in (gh auth login)?' }
            $is = gh release view "v$Version" --repo $repository --json isDraft --jq .isDraft
            if ($LASTEXITCODE) { Stop-With "there is no draft of $Version; start the release workflow first" }
            if ($is -ne 'true') { Stop-With "$Version is published already; a release is signed before that" }
            # Whoever has a package without a signed text gets the next version by hand, so nobody
            # is left out: all packages are signed, or none.
            $there = @(gh release view "v$Version" --repo $repository --json assets --jq '.assets[].name')
            if ($LASTEXITCODE) { Stop-With "GitHub CLI does not say what is in the draft of $Version, see above" }
            $missing = @($packages | Where-Object { $there -cnotcontains $_.Name } | ForEach-Object { $_.Name })
            if ($missing.Count) { Stop-With "the draft has no $($missing -join ' and no '). The packages of a release are signed together; nothing was signed" }
            foreach ($one in $packages) {
                gh release download "v$Version" --repo $repository --pattern $one.Name --dir $place
                if ($LASTEXITCODE) { Stop-With "$($one.Name) could not be fetched, see above; nothing was signed" }
                $file = Join-Path $place $one.Name
                # Whoever could put another file into the draft could not make this proof: GitHub
                # gives it to the workflow alone, with the commit the file was built from. Whoever
                # took over the account could let a computer of their own run the workflow: that
                # counts for nothing either.
                gh attestation verify $file --repo $repository --signer-workflow "$repository/.github/workflows/release.yml" --source-digest $commit --deny-self-hosted-runners
                if ($LASTEXITCODE) { Stop-With "nothing proves that the release workflow built $($one.Name) on a computer of GitHub, from commit $commit, the one on this computer. Do not publish the draft" }
                $one.File = $file
            }
        } finally { Pop-Location }
    }
    foreach ($one in $packages) {
        # Only a Mac opens a disk image. What the workflow built is held against its list there
        # (try-package-macos.sh); here it has to be an image at all, which it says at its end.
        if ($one.Name.EndsWith('.dmg')) {
            $image = [IO.File]::OpenRead($one.File)
            try {
                $end = [byte[]]::new(4)
                if ($image.Length -ge 512) { [void]$image.Seek(-512, [IO.SeekOrigin]::End); [void]$image.Read($end, 0, 4) }
            } finally { $image.Dispose() }
            if ([Text.Encoding]::ASCII.GetString($end) -cne 'koly') { Stop-With "$($one.Name) is no disk image" }
            continue
        }
        # The list in it says the version once more; without one EasyLabs cannot update itself to it.
        $list = Read-List $one.File
        if (-not $list) { Stop-With "$($one.Name) has no list of its files; the scripts of this source that make packages write one" }
        if ($list.version -cne $Version -or $list.system -cne $one.System) { Stop-With "the files in $($one.Name) are those of $($list.version) for $($list.system)" }
    }

    # --- What is signed ----------------------------------------------------------------------
    if (-not $Changes) {
        $Changes = Join-Path $place 'changes.txt'
        & (Join-Path $PSScriptRoot 'check-release.ps1') -Final:(-not $Version.Contains('-')) -Notes $Changes | Out-Null
        if ($LASTEXITCODE) { Stop-With 'the source on this computer does not fit together, see above' }
        if ([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')) -notmatch '(?s)\[workspace\.package\]\s+version = "([^"]+)"' -or $Matches[1] -cne $Version) { Stop-With "the source on this computer is not that of $Version" }
    }
    $told = [IO.File]::ReadAllText($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Changes), $utf8).Replace("`r`n", "`n").Trim()
    if (-not $told) { Stop-With 'the text of the changes is empty' }
    $shown = foreach ($one in $packages) {
        $bytes = (Get-Item -LiteralPath $one.File).Length
        $sum = (Get-FileHash -LiteralPath $one.File -Algorithm SHA256).Hash.ToLowerInvariant()
        $one.Text = $utf8.GetBytes("EasyLabs update 1`nversion $Version`nsystem $($one.System)`nbytes $bytes`nsha256 $sum`n`n$told`n")
        if ($one.Text.Length -gt 60KB) { Stop-With 'the text of the changes is too long: EasyLabs reads 64 KiB' }
        "File:     $($one.Name), $([Math]::Round($bytes / 1MB, 1)) MB"
        "SHA-256:  $sum"
    }
    @"

Version:  $Version
$($shown -join "`n")

$told

"@
    # --- The signature -----------------------------------------------------------------------
    if (-not $Password) {
        # new-update-keys.ps1 leaves the password beside the key: that of the main key locked by
        # Windows, that of the spare key as a text.
        $locked = [IO.Path]::ChangeExtension($Key, '.password')
        $beside = (Test-Path -LiteralPath $locked) -or (Test-Path -LiteralPath "$locked.txt")
        if ($beside -and -not $Yes -and (Read-Host 'Sign it? (yes/no)').Trim() -notin 'yes', 'y') { Stop-With 'nothing was signed' }
        if (Test-Path -LiteralPath $locked) {
            # A file that cannot be read just now is not one that Windows will never open again.
            $closed = [IO.File]::ReadAllText($locked).Trim()
            try { $Password = ConvertTo-SecureString $closed }
            catch { Stop-With 'only the account that made the key opens it, on the computer it was made on. If that is gone, the spare key takes its place: docs/building.md says how' }
        } elseif ($beside) { $Password = [Net.NetworkCredential]::new('', [IO.File]::ReadAllText("$locked.txt").Trim()).SecurePassword }
        else { $Password = Read-Host "Password of $([IO.Path]::GetFileName($Key)) (Ctrl+C signs nothing)" -AsSecureString }
    }
    $signer = [Security.Cryptography.ECDsa]::Create()
    try {
        try { $signer.ImportFromEncryptedPem([IO.File]::ReadAllText($Key), [Net.NetworkCredential]::new('', $Password).Password) }
        catch { Stop-With 'the key does not open: the password is wrong, or the file is no key' }
        if ($signer.KeySize -ne 256) { Stop-With 'this is no key for EasyLabs (new-update-keys.ps1 makes them)' }
        $point = $signer.ExportParameters($false).Q
        $public = [Convert]::ToHexString([byte[]]($point.X + $point.Y)).ToLowerInvariant()
        # Versions that are out know the keys of their own source. This one must know the key, too.
        $known = [IO.File]::ReadAllText((Join-Path $root 'crates/easylabs-update/src/keys.rs')).Contains("""$public""")
        if (-not $known) {
            if ($draft) { Stop-With 'EasyLabs does not know this key: it is not in crates/easylabs-update/src/keys.rs. When a key was lost, docs/building.md says which line changes' }
            'Note: the EasyLabs of this source does not know this key.'
        }
        # The version people have must know it as well: it would refuse this one and tell them that it
        # is not ours.
        if ($draft) {
            $last = gh release list --repo $repository --exclude-drafts --limit 1 --json tagName --jq '.[].tagName'
            if ($LASTEXITCODE) { Stop-With 'GitHub CLI does not say which version is out, see above' }
            if ($last) {
                $theirs = gh api "repos/$repository/contents/crates/easylabs-update/src/keys.rs?ref=$last" -H 'Accept: application/vnd.github.raw+json' | Out-String
                if ($LASTEXITCODE) { Stop-With "the keys that $last knows could not be read, see above" }
                if ($theirs -match '"[0-9a-f]{128}"' -and -not $theirs.Contains("""$public""")) { Stop-With "$last is out and does not know this key, so it would refuse $Version. When a key was lost, docs/building.md says which one signs" }
            }
        }
        $sha256 = [Security.Cryptography.HashAlgorithmName]::SHA256
        foreach ($one in $packages) {
            $one.Signature = $signer.SignData($one.Text, $sha256)
            if ($one.Signature.Length -ne 64 -or -not $signer.VerifyData($one.Text, $one.Signature, $sha256)) { Stop-With 'a signature does not hold; nothing was written' }
        }
    } finally { $signer.Dispose() }
    $signed = @(foreach ($one in $packages) {
        [IO.File]::WriteAllBytes("$($one.File).signed", [byte[]]($utf8.GetBytes("signature $([Convert]::ToHexString($one.Signature).ToLowerInvariant())`n") + $one.Text))
        "$($one.File).signed"
    })

    if ($draft) {
        gh release upload "v$Version" @signed --repo $repository --clobber
        if ($LASTEXITCODE) { Stop-With 'not every signed text got into the draft. Do not publish it yet; start this script again' }
        "The draft of $Version is signed, for Windows, Linux and macOS. Now look at it once more and press ""Publish release""."
    } else { "Signed: $signed" }
} finally { Remove-Item -LiteralPath $place -Recurse -Force -ErrorAction SilentlyContinue }
exit 0
