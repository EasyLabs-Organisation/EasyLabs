# Runs cargo for this workspace with the pinned Windows toolchain (x86_64-pc-windows-gnu).
# It sets no resource limit itself: start it through capped.ps1 next to it (EasyLabs' own
# easylabs-cap) or through any other launcher that puts it in a capped job object.
# It runs in Windows PowerShell 5.1 and in PowerShell 7.
#
#   cargo.ps1 "<cargo arguments as one string>" [target-folder-name] [toolchain]
#
# Example: cargo.ps1 "test --locked --offline --workspace"
#
# Environment:
#   EASYLABS_FETCH=1        allow the network (for `cargo fetch --locked`); offline otherwise.
#   EASYLABS_TOOLS=<folder> a folder with dlltool.exe, put in front of PATH (see docs/building.md).
#   EASYLABS_KEEP_PATHS=1   do not remap local paths in release builds (see below).
$ErrorActionPreference = 'Stop'
if ($args.Count -lt 1) { [Console]::Error.WriteLine('cargo.ps1: the cargo arguments are missing'); exit 2 }
$cargoArgs = [string]$args[0]
# The arguments are handed to cmd.exe below. Characters cmd.exe reads as commands,
# redirections or variables would let an argument start another program, so they are
# refused; cargo arguments never need them.
if ($cargoArgs -match '[&|<>^%!\r\n]') { [Console]::Error.WriteLine('cargo.ps1: the cargo arguments hold a character cmd.exe would interpret (& | < > ^ % ! or a line break)'); exit 2 }
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$targetName = if ($args.Count -ge 2 -and $args[1]) { [string]$args[1] } else { '' }
# The target folder name becomes a folder under target\; it may not lead elsewhere.
if ($targetName -and $targetName -notmatch '^[A-Za-z0-9_-]+$') { [Console]::Error.WriteLine('cargo.ps1: the target folder name may hold only letters, digits, _ and -'); exit 2 }
$toolchain = if ($args.Count -ge 3 -and $args[2]) { [string]$args[2] } else { '1.99.1-x86_64-pc-windows-gnu' }
$env:RUSTUP_TOOLCHAIN = $toolchain
# Offline by default. EASYLABS_FETCH=1 allows the network, for the one step that downloads
# dependencies (`cargo fetch --locked`).
if ($env:EASYLABS_FETCH -eq '1') { $env:CARGO_NET_OFFLINE = 'false' } else { $env:CARGO_NET_OFFLINE = 'true' }
$env:CARGO_TERM_COLOR = 'never'
if ($targetName) { $env:CARGO_TARGET_DIR = Join-Path $root ("target\" + $targetName) }
Set-Location -LiteralPath $root
# cargo is taken from PATH; where PATH does not hold it, from the usual rustup folder.
$cargo = 'cargo'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $home_bin = if ($env:CARGO_HOME) { Join-Path $env:CARGO_HOME 'bin' } else { Join-Path $env:USERPROFILE '.cargo\bin' }
    if (-not (Test-Path -LiteralPath (Join-Path $home_bin 'cargo.exe'))) { [Console]::Error.WriteLine('cargo.ps1: cargo was not found'); exit 2 }
    $env:PATH = $home_bin + ';' + $env:PATH
}
# The GNU target needs a `dlltool.exe` to write import libraries. EASYLABS_TOOLS names a
# folder that holds one; it is put in front of PATH. Without it, dlltool.exe must be on PATH.
if ($env:EASYLABS_TOOLS) {
    if (-not (Test-Path -LiteralPath $env:EASYLABS_TOOLS -PathType Container)) { [Console]::Error.WriteLine('cargo.ps1: EASYLABS_TOOLS is not a folder'); exit 2 }
    $env:PATH = $env:EASYLABS_TOOLS + ';' + $env:PATH
}
if (-not (Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
    [Console]::Error.WriteLine('cargo.ps1: note: dlltool.exe is not on PATH; the build will fail where a package needs import libraries (see docs/building.md)')
}
# A release build would otherwise carry the absolute paths of the registry sources, the
# toolchain and this folder (for example in panic messages), and with them the name of the
# user folder. They are remapped to neutral names. RUSTFLAGS cannot be used for this: it
# would replace the linker settings of .cargo/config.toml, so the flags are added with
# --config, which cargo merges with them.
$extra = ''
if ($cargoArgs -match '(^|\s)(--release|-r|--profile\s+release)(\s|$)' -and $env:EASYLABS_KEEP_PATHS -ne '1') {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
    $maps = @(@($root, '/easylabs'), @($cargoHome, '/cargo'), @($rustupHome, '/rustup'))
    $flags = @()
    foreach ($map in $maps) {
        $from = [string]$map[0]
        if ($from -match "['`"%!^&|<>]") { [Console]::Error.WriteLine("cargo.ps1: note: a path holds a character that cannot be passed on and is not remapped: $from"); continue }
        $flags += "'--remap-path-prefix=$from=$($map[1])'"
    }
    if ($flags.Count -gt 0) {
        $extra = ' --config "target.x86_64-pc-windows-gnu.rustflags=[' + ($flags -join ',') + ']"'
        [Console]::Error.WriteLine('cargo.ps1: release build: local paths are remapped to /easylabs, /cargo and /rustup')
    }
}
$started = Get-Date
# The added options go before a ` -- `, after which arguments belong to the program run.
$split = $cargoArgs.IndexOf(' -- ')
$line = if ($split -ge 0) { $cargoArgs.Substring(0, $split) + $extra + $cargoArgs.Substring($split) } else { $cargoArgs + $extra }
& cmd.exe /d /c "$cargo $line 2>&1"
$code = $LASTEXITCODE
[Console]::Error.WriteLine(('cargo.ps1: exit {0} after {1:N0} s ({2})' -f $code, ((Get-Date) - $started).TotalSeconds, $toolchain))
exit $code
