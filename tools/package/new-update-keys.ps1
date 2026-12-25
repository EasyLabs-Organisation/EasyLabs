# Makes the two keys that say which release of EasyLabs is ours. Done once, by the owner of the
# project, on their own computer. Needs PowerShell 7, no network, and replaces no file.
#
#   pwsh tools\package\new-update-keys.ps1 [-Out <folder>] [-AskPasswords]
#
# It writes two keys, each encrypted, and nobody has to think of a password for them:
#
#   easylabs-main-key.pem   signs every release (tools/package/sign-release.ps1). It stays on this
#                           computer. Its password lies beside it (easylabs-main-key.password),
#                           locked by Windows: only this account on this computer opens it.
#   easylabs-spare-key.pem  only for the day the main key is lost or stolen. It goes to a USB stick
#                           together with its password (easylabs-spare-key.password.txt): that stick
#                           is the spare key, so keep it as you keep the key of your home.
#
# They belong to the owner alone: never in the source, never on GitHub, never in a mail.
# The two lines printed at the end are public; they go into crates/easylabs-update/src/keys.rs.
# If one of the keys is lost some day, the other one has to stay there: docs/building.md says how.
#
#   -Out           the folder for the files (default: "EasyLabs keys" in the home folder of this
#                  account: the protected folders of Windows, such as Documents, may be closed to
#                  PowerShell). It may not lie in a folder that git keeps.
#   -AskPasswords  asks for a password for each key and writes none. Linux and macOS always ask:
#                  this lock is one of Windows.
#
# Exit codes: 0 done, 1 nothing was made.
[CmdletBinding()]
param([string]$Out = '', [switch]$AskPasswords, [securestring]$MainPassword, [securestring]$SparePassword)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("new-update-keys.ps1: $why"); exit 1 }
if ($PSVersionTable.PSVersion.Major -lt 7) { Stop-With 'start it with PowerShell 7: pwsh tools\package\new-update-keys.ps1' }

if (-not $Out) { $Out = Join-Path $HOME 'EasyLabs keys' }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
for ($above = $Out; $above; $above = [IO.Path]::GetDirectoryName($above)) {
    if (Test-Path -LiteralPath (Join-Path $above '.git')) { Stop-With "$Out lies in $above, which git keeps; a key must never get there. Choose another folder with -Out" }
}
$files = 'easylabs-main-key.pem', 'easylabs-spare-key.pem', 'public-keys.txt', 'easylabs-main-key.password', 'easylabs-spare-key.password.txt' | ForEach-Object { Join-Path $Out $_ }
foreach ($file in $files) { if (Test-Path -LiteralPath $file) { Stop-With "$file is there already. A key is never replaced: releases that are out need it" } }

function Read-Plain([securestring]$secret) { return [Net.NetworkCredential]::new('', $secret).Password }
function Read-Password([string]$what) {
    while ($true) {
        $first = Read-Host "Password for the $what (at least 12 characters; each shows as *)" -AsSecureString
        if ((Read-Plain $first).Length -lt 12) { Write-Host 'That is too short.'; continue }
        $again = Read-Host 'The same password again' -AsSecureString
        if ((Read-Plain $first) -ceq (Read-Plain $again)) { return $first }
        Write-Host 'The two were not the same. Once more, please.'
    }
}
# No command is given a password as a text: Windows can be told to log what commands are given.
function New-Password { return [Net.NetworkCredential]::new('', [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)).ToLowerInvariant()).SecurePassword }
$kept = @()
if ($IsWindows -and -not ($AskPasswords -or $MainPassword -or $SparePassword)) {
    $MainPassword = New-Password
    $SparePassword = New-Password
    # Windows locks what ConvertFrom-SecureString writes with the account and the computer.
    $locked = ConvertFrom-SecureString $MainPassword
    if ((Read-Plain (ConvertTo-SecureString $locked)) -cne (Read-Plain $MainPassword)) { Stop-With 'Windows does not open again what it locked; start again with -AskPasswords' }
    $kept = @(@($files[3], $locked), @($files[4], (Read-Plain $SparePassword)))
}
if (-not $MainPassword) { $MainPassword = Read-Password 'main key' }
if (-not $SparePassword) { $SparePassword = Read-Password 'spare key' }
foreach ($password in $MainPassword, $SparePassword) { if ((Read-Plain $password).Length -lt 12) { Stop-With 'a password needs at least 12 characters' } }
if ((Read-Plain $MainPassword) -ceq (Read-Plain $SparePassword)) { Stop-With 'the two passwords have to differ: whoever finds one must not have both keys' }

# --- The keys: ECDSA on the curve P-256, encrypted with AES-256 --------------------------------
$sha256 = [Security.Cryptography.HashAlgorithmName]::SHA256
$how = [Security.Cryptography.PbeParameters]::new([Security.Cryptography.PbeEncryptionAlgorithm]::Aes256Cbc, $sha256, 600000)
$public = @()
$texts = foreach ($password in $MainPassword, $SparePassword) {
    $key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
    try {
        $text = $key.ExportEncryptedPkcs8PrivateKeyPem((Read-Plain $password), $how)
        $point = $key.ExportParameters($false).Q
        $public += [Convert]::ToHexString([byte[]]($point.X + $point.Y)).ToLowerInvariant()
    } finally { $key.Dispose() }
    # What is written has to open with the password again, or the key would be lost at once.
    $check = [Security.Cryptography.ECDsa]::Create()
    try {
        $check.ImportFromEncryptedPem($text, (Read-Plain $password))
        $point = $check.ExportParameters($false).Q
        if ([Convert]::ToHexString([byte[]]($point.X + $point.Y)) -ne $public[-1]) { Stop-With 'a key could not be read again; nothing was written' }
    } finally { $check.Dispose() }
    $text
}
$utf8 = [Text.UTF8Encoding]::new($false)
$lines = "const MAIN_KEY: &str = ""$($public[0])"";", "const SPARE_KEY: &str = ""$($public[1])"";"
# The public lines come last, so that where they are, the rest is whole: with a key whose password
# was never written nobody could sign again. What a start does not finish it takes away.
$made = @()
$whole = $false
$why = ''
try {
    [void](New-Item -ItemType Directory -Force -Path $Out)
    foreach ($pair in $kept + @(@($files[0], $texts[0]), @($files[1], $texts[1]), @($files[2], ($lines -join "`n")))) {
        $stream = [IO.File]::Open($pair[0], [IO.FileMode]::CreateNew)
        $made += $pair[0]
        try { $bytes = $utf8.GetBytes($pair[1] + "`n"); $stream.Write($bytes, 0, $bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
    }
    $whole = $true
} catch { $why = $_.Exception.GetBaseException().Message } finally {
    if (-not $whole) { foreach ($file in $made) { Remove-Item -LiteralPath $file -Force -ErrorAction Ignore } }
}
if (-not $whole) { Stop-With "nothing was made, because the keys could not be written to ${Out}: $why -Out names another folder" }

$then = if ($kept.Count) {
    @'
  1. Move easylabs-spare-key.pem and easylabs-spare-key.password.txt to a USB stick: cut them here
     and paste them there. That stick is the spare key: put it in a safe place.
  2. See that neither of them is left on this computer, not even in the Recycle Bin: whoever finds
     them has the spare key. The main key stays here, and only your account on this computer opens it.
  3. Hand over these two lines for crates/easylabs-update/src/keys.rs. They are public and also
     stand in public-keys.txt:
'@
} else {
    @'
  1. Copy easylabs-main-key.pem and easylabs-spare-key.pem to a USB stick.
  2. Delete easylabs-spare-key.pem on this computer. It stays on the stick alone.
  3. Write both passwords on paper and keep the paper apart from the stick.
     Nobody can bring a forgotten password back.
  4. Hand over these two lines for crates/easylabs-update/src/keys.rs. They are public and also
     stand in public-keys.txt:
'@
}
@"

The two keys are in $Out

What to do now:
$then

$($lines -join "`n")
"@
exit 0
