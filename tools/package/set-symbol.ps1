# Puts a symbol into a program for Windows, so that the Explorer, the taskbar and shortcuts show
# it. The program is changed in place; it is meant for the copies a package is made of. Uses only
# what belongs to Windows. Runs in Windows PowerShell 5.1 and in PowerShell 7.
#
#   set-symbol.ps1 -Program <file.exe> -Symbol <file.ico>
#
# Exit codes: 0 done, 1 something is missing, no symbol, or Windows refused.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Program, [Parameter(Mandatory = $true)][string]$Symbol)
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'
function Stop-With([string]$why) { [Console]::Error.WriteLine("set-symbol.ps1: $why"); exit 1 }

foreach ($file in $Program, $Symbol) { if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { Stop-With "$file is missing" } }
$Program = (Resolve-Path -LiteralPath $Program).ProviderPath
[byte[]]$bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Symbol).ProviderPath)

# --- The symbol: a list of pictures of one motif in several sizes ------------------------------
# A file begins with 0, 1 and the number of pictures, each two bytes. 16 bytes follow for every
# picture: its size and colours in twelve, where it lies in the file in the last four. A program
# holds each picture by itself, and a list like the one of the file, whose entries end in the
# number of the picture instead, in two bytes.
$count = if ($bytes.Length -ge 6) { [BitConverter]::ToUInt16($bytes, 4) } else { 0 }
if ($count -eq 0 -or [BitConverter]::ToUInt32($bytes, 0) -ne 0x00010000 -or $bytes.Length -lt 6 + 16 * $count) { Stop-With "$Symbol holds no symbol" }
$list = New-Object byte[] (6 + 14 * $count)
[Array]::Copy($bytes, 0, $list, 0, 6)
$pictures = @()
for ($at = 0; $at -lt $count; $at++) {
    $entry = 6 + 16 * $at
    $length = [BitConverter]::ToUInt32($bytes, $entry + 8)
    $start = [BitConverter]::ToUInt32($bytes, $entry + 12)
    if ($length -eq 0 -or [long]$start + $length -gt $bytes.Length) { Stop-With "$Symbol ends in the middle of a picture" }
    $picture = New-Object byte[] $length
    [Array]::Copy($bytes, [long]$start, $picture, 0, [long]$length)
    $pictures += , $picture
    [Array]::Copy($bytes, $entry, $list, 6 + 14 * $at, 12)
    [Array]::Copy([BitConverter]::GetBytes([uint16]($at + 1)), 0, $list, 6 + 14 * $at + 12, 2)
}

# --- Into the program -------------------------------------------------------------------------
if (-not ('EasyLabs.Package.Resources' -as [type])) {
    Add-Type -Namespace EasyLabs.Package -Name Resources -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern IntPtr BeginUpdateResourceW(string file, [MarshalAs(UnmanagedType.Bool)] bool deleteAll);
[DllImport("kernel32.dll", SetLastError = true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool UpdateResourceW(IntPtr update, IntPtr kind, IntPtr name, ushort language, byte[] data, uint length);
[DllImport("kernel32.dll", SetLastError = true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool EndUpdateResourceW(IntPtr update, [MarshalAs(UnmanagedType.Bool)] bool discard);
'@
}
function Get-Reason { (New-Object ComponentModel.Win32Exception ([Runtime.InteropServices.Marshal]::GetLastWin32Error())).Message }
$onePicture = [IntPtr]3; $aList = [IntPtr]14; $noLanguage = [uint16]0
$update = [EasyLabs.Package.Resources]::BeginUpdateResourceW($Program, $false)
if ($update -eq [IntPtr]::Zero) { Stop-With "$Program cannot be changed: $(Get-Reason)" }
$fits = $true
for ($at = 0; $fits -and $at -lt $count; $at++) {
    $fits = [EasyLabs.Package.Resources]::UpdateResourceW($update, $onePicture, [IntPtr]($at + 1), $noLanguage, $pictures[$at], [uint32]$pictures[$at].Length)
}
if ($fits) { $fits = [EasyLabs.Package.Resources]::UpdateResourceW($update, $aList, [IntPtr]1, $noLanguage, $list, [uint32]$list.Length) }
$why = if ($fits) { '' } else { Get-Reason }
# Nothing is written before this call, and nothing at all when something did not fit.
$written = [EasyLabs.Package.Resources]::EndUpdateResourceW($update, -not $fits)
if (-not $fits) { Stop-With "$Program takes no symbol: $why" }
if (-not $written) { Stop-With "$Program was not written: $(Get-Reason)" }
exit 0
