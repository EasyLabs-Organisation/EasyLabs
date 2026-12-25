# Runs cargo.ps1 under EasyLabs' own resource cap (easylabs-cap), so that a build cannot use
# more memory or processor time than given. Optional: a plain `cargo build --locked` works
# without it. Windows only. Runs in Windows PowerShell 5.1 and in PowerShell 7.
#
#   capped.ps1 [-MemoryMiB 16384] [-CpuPercent 50] "<cargo arguments as one string>" [target-folder-name] [toolchain]
#
# Example: powershell -NoProfile -ExecutionPolicy Bypass -File tools\cap\capped.ps1 -MemoryMiB 16384 -CpuPercent 50 "test --locked --offline --workspace"
#
# The first run builds easylabs-cap itself (a small crate, without a cap) into
# target\cap-tool. The cap covers cargo and every process it starts: a build that needs more
# memory than allowed fails with an out-of-memory error instead of freezing the computer.
[CmdletBinding(PositionalBinding = $false)]
param(
    [ValidateRange(256, 1048576)][int]$MemoryMiB = 16384,
    [ValidateRange(1, 100)][int]$CpuPercent = 50,
    [Parameter(ValueFromRemainingArguments)][string[]]$Rest = @()
)
$ErrorActionPreference = 'Stop'
if ($Rest.Count -lt 1) { [Console]::Error.WriteLine('capped.ps1: the cargo arguments are missing'); exit 2 }
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$cargoScript = Join-Path $PSScriptRoot 'cargo.ps1'
$capTool = Join-Path $root 'target\cap-tool\release\easylabs-cap.exe'
$shell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'

if (-not (Test-Path -LiteralPath $capTool -PathType Leaf)) {
    [Console]::Error.WriteLine('capped.ps1: building easylabs-cap first (target\cap-tool)')
    & $shell -NoProfile -ExecutionPolicy Bypass -File $cargoScript 'build --locked --offline --release -p easylabs-caps --bin easylabs-cap' 'cap-tool'
    if ($LASTEXITCODE -ne 0) { [Console]::Error.WriteLine('capped.ps1: easylabs-cap could not be built'); exit $LASTEXITCODE }
}

# Each argument for cargo.ps1 is passed as one argument of the capped program.
$arguments = @('--memory-mib', [string]$MemoryMiB, '--cpu-percent', [string]$CpuPercent, '--', $shell, '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $cargoScript) + $Rest
& $capTool @arguments
exit $LASTEXITCODE
