#requires -Version 7.4
# Prepares a computer of GitHub for building EasyLabs: the pinned toolchain, the system packages
# the build needs, and the dependencies of Cargo.lock. The later steps of the job find the
# toolchain through the environment. On macOS nothing but the toolchain is missing: those computers
# have the command line tools of Xcode. Made for the workflows next to it; on your own computer
# follow docs/building.md.
#
#   prepare.ps1 [-Components <names>] [-Drawing]
#
#   -Components  parts of the toolchain besides the compiler, for example rustfmt, clippy
#   -Drawing     Linux: also the software renderer the picture tests draw with
param([string[]]$Components = @(), [switch]$Drawing)
Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
# A program that ends with an error stops the script.
$PSNativeCommandUseErrorActionPreference = $true
Set-Location -LiteralPath (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))

function Set-ForTheJob([string]$Name, [string]$Value) {
    Set-Item -LiteralPath "env:$Name" -Value $Value
    if ($env:GITHUB_ENV) { Add-Content -LiteralPath $env:GITHUB_ENV -Value "$Name=$Value" }
    "$Name=$Value"
}

# --- Linux: system packages --------------------------------------------------------------------
if ($IsLinux) {
    # pkg-config and libssl-dev: the encrypted connections go through the OpenSSL of the system.
    $packages = @('pkg-config', 'libssl-dev')
    # The software renderer of Mesa (lavapipe) and the loader that finds it.
    if ($Drawing) { $packages += 'libvulkan1', 'mesa-vulkan-drivers' }
    # The list also names sources of others, which are out of order now and then. What counts is
    # whether the packages can be installed.
    try { sudo apt-get update -q -o Acquire::Retries=3 } catch { "note: $_" }
    sudo apt-get install -y -q --no-install-recommends -o Acquire::Retries=3 @packages
}

# --- Windows: dlltool --------------------------------------------------------------------------
# The GNU target writes import libraries with dlltool.exe. The computers of GitHub have
# MinGW-w64; its bin folder holds one.
if ($IsWindows -and -not (Get-Command dlltool.exe -ErrorAction Ignore)) {
    $folder = 'C:\mingw64\bin', 'C:\msys64\mingw64\bin', 'C:\msys64\ucrt64\bin' | Where-Object { Test-Path -LiteralPath "$_\dlltool.exe" } | Select-Object -First 1
    if (-not $folder) { throw 'dlltool.exe was not found on this computer' }
    $env:PATH = "$folder;$env:PATH"
    if ($env:GITHUB_PATH) { Add-Content -LiteralPath $env:GITHUB_PATH -Value $folder }
    "dlltool.exe from $folder"
}

# --- The toolchain -----------------------------------------------------------------------------
$pinned = [IO.File]::ReadAllText((Join-Path $PWD 'rust-toolchain.toml'))
if ($pinned -notmatch '(?m)^channel = "([0-9.]+)"') { throw 'rust-toolchain.toml names no version' }
# The tested Windows toolchain is the GNU one; the computers of GitHub default to MSVC.
$toolchain = if ($IsWindows) { "$($Matches[1])-x86_64-pc-windows-gnu" } else { $Matches[1] }
$wanted = @($Components | ForEach-Object { '--component'; $_ })
rustup toolchain install $toolchain --profile minimal --no-self-update @wanted
Set-ForTheJob 'RUSTUP_TOOLCHAIN' $toolchain
# .cargo/config.toml allows six compilers at a time; a small computer has neither the
# processors nor the memory for them.
Set-ForTheJob 'CARGO_BUILD_JOBS' ([Environment]::ProcessorCount)
rustc -vV

# --- The dependencies --------------------------------------------------------------------------
# The workflow keeps the compiled dependencies under this name. It changes with every file that
# has a say in how they are compiled.
$files = @('Cargo.lock', 'Cargo.toml', '.cargo/config.toml', 'rust-toolchain.toml', '.github/workflows/ci.yml') + @(Get-ChildItem -Path 'crates/*/Cargo.toml', 'tools/*/Cargo.toml' | ForEach-Object { "$($_.Directory.Parent.Name)/$($_.Directory.Name)/Cargo.toml" } | Sort-Object)
$sums = @($files | ForEach-Object { "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash) $_" }) -join "`n"
$sum = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($sums)))
Set-ForTheJob 'DEPENDENCIES_KEY' $sum.Substring(0, 20).ToLowerInvariant()
$env:CARGO_NET_RETRY = '10'
cargo fetch --locked
exit 0
