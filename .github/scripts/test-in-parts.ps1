#requires -Version 7.4
# Builds and runs the tests of a group of crates in parts. All test programs together need far
# more disk space than a computer of GitHub has: this script builds a few of them, runs them,
# deletes them and goes on with the next few. One that fails, does not compile or hangs does not
# keep the others from running. It works on Windows, Linux and macOS, also on your own computer.
#
#   test-in-parts.ps1 [-Group <name>] [-Crates <names>] [-Tests <names>] [-Ignored]
#                     [-Minutes <n>] [-QuietMinutes <n>] [-AllGroups]
#   test-in-parts.ps1 -KeepDependencies
#
#   -Group             engine, runs, window, core (every other crate) or all (default)
#   -Crates            only these crates instead of a group, separated by spaces;
#                      "ir data" stands for easylabs-ir and easylabs-data
#   -Tests             of these crates only the test programs with one of these names, separated by
#                      spaces; "design_* *_pictures" stands for every name that fits one of the two
#   -Ignored           only the tests that do not run unless somebody asks for them (#[ignore])
#   -Minutes           after so long it stops and names what did not run (default: no limit)
#   -QuietMinutes      a test program that prints nothing for so long is ended (default: 30)
#   -AllGroups         the other groups are tested as well, each on its own: that this one has no
#                      test program of -Tests is an error only if no other crate has one either
#   -KeepDependencies  build nothing; delete from the build folder what belongs to this workspace,
#                      so that only the compiled dependencies are left to be kept for the next run
#
# What failed is listed at the end. target/ci-output then holds that list with the messages of the
# failed tests (failed.txt), the whole output of the parts with a failure, and the new pictures of
# failed comparisons.
#
# Exit codes: 0 everything passed, 1 something failed or could not be run.
param(
    [string]$Group = 'all',
    [string]$Crates = '',
    [string]$Tests = '',
    [switch]$Ignored,
    [double]$Minutes = 0,
    [double]$QuietMinutes = 30,
    [switch]$AllGroups,
    [switch]$KeepDependencies,
    [string]$Cargo = 'cargo'
)
Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$utf8 = [Text.UTF8Encoding]::new($false)
$onGitHub = $env:GITHUB_ACTIONS -eq 'true'
function Stop-With([string]$Why) { [Console]::Error.WriteLine("test-in-parts.ps1: $Why"); exit 1 }

# Crates whose test programs are large, because they hold the computing engine or the interface.
# Each group builds these dependencies once. The crate with the longest tests comes last, so
# that a time limit costs as few of the others as possible.
$groups = @{
    engine = @('easylabs-std', 'easylabs-engine')
    runs   = @('easylabs-remote', 'easylabs-live', 'easylabs-cli', 'easylabs-worker')
    window = @('easylabs-gui', 'easylabs-graph-view', 'easylabs-egui-kit')
}
# Tests of the crate on the left start programs of the crates on the right.
$starts = @{
    'easylabs-cli'    = @('easylabs-worker')
    'easylabs-gui'    = @('easylabs-worker')
    'easylabs-live'   = @('easylabs-worker', 'easylabs-cli')
    'easylabs-remote' = @('easylabs-worker')
}
# A part holds this many small test programs, or a third as many large ones.
$partSize = 36

# --- The crates of the workspace and their targets ---------------------------------------------

$cargoFile = (Get-Command -Name $Cargo -CommandType Application -ErrorAction Ignore | Select-Object -First 1)?.Source
if (-not $cargoFile) { Stop-With "$Cargo was not found" }
[Console]::OutputEncoding = $utf8
$answer = & $cargoFile metadata --no-deps --format-version 1 --locked --offline | Out-String
if ($LASTEXITCODE) { Stop-With 'cargo metadata failed' }
$workspace = ConvertFrom-Json -InputObject $answer -AsHashtable
$target = [string]$workspace['target_directory']
$targetsOf = [ordered]@{}
foreach ($package in $workspace['packages'] | Sort-Object { $_['name'] }) { $targetsOf[$package['name']] = @($package['targets']) }
function Get-Target([string]$Crate, [string]$Kind) { @($targetsOf[$Crate] | Where-Object { @($_['kind']) -contains $Kind }) }

# --- Only the compiled dependencies stay ---------------------------------------------------------

if ($KeepDependencies) {
    # cargo names what it builds after the package or the target, followed by a dash and a checksum.
    $own = @($targetsOf.Keys) + @($targetsOf.Values | ForEach-Object { $_ } | ForEach-Object { $_['name'] })
    $own = @($own | ForEach-Object { $_; $_.Replace('-', '_') } | Sort-Object -Unique | ForEach-Object { [regex]::Escape($_) })
    $libraries = @($targetsOf.Keys | ForEach-Object { 'lib' + [regex]::Escape($_.Replace('-', '_')) })
    $ours = [regex]::new('^(?:' + (($own + $libraries) -join '|') + ')-[0-9a-f]{16}(?:\.|$)', 'Compiled')
    $built = Join-Path $target 'debug'
    $before = $after = 0L
    foreach ($entry in Get-ChildItem -LiteralPath $built -Force -ErrorAction Ignore) {
        if ($entry.Name -in 'deps', 'build', '.fingerprint') {
            foreach ($inner in Get-ChildItem -LiteralPath $entry.FullName -Force) {
                $size = if ($inner -is [IO.FileInfo]) { $inner.Length } else { 0 }
                $before += $size
                if ($ours.IsMatch($inner.Name)) { Remove-Item -LiteralPath $inner.FullName -Recurse -Force } else { $after += $size }
            }
        } else { Remove-Item -LiteralPath $entry.FullName -Recurse -Force }
    }
    'Compiled code: {0:N0} MB, of it dependencies: {1:N0} MB' -f ($before / 1MB), ($after / 1MB)
    exit 0
}

# --- What is to be tested --------------------------------------------------------------------------

$named = @($Crates -split '[\s,]+' | Where-Object { $_ })
if ($named.Count) {
    $chosen = @(foreach ($name in $named) {
        $crate = if ($targetsOf.Contains($name)) { $name } else { "easylabs-$name" }
        if (-not $targetsOf.Contains($crate)) { Stop-With "there is no crate $name" }
        $crate
    }) | Select-Object -Unique
    $title = $chosen -join ', '
} else {
    $large = @($groups.Values | ForEach-Object { $_ })
    foreach ($crate in $large) { if (-not $targetsOf.Contains($crate)) { Stop-With "the groups name $crate, which is no crate of the workspace" } }
    $chosen = switch ($Group) {
        'all' { @($targetsOf.Keys) }
        'core' { @($targetsOf.Keys | Where-Object { $large -notcontains $_ }) }
        { $groups.ContainsKey($Group) } { $groups[$Group] }
        default { Stop-With "there is no group $Group; there are core, $(@($groups.Keys | Sort-Object) -join ', ') and all" }
    }
    $title = $Group
}
$chosen = @($chosen)
$patterns = @($Tests -split '[\s,]+' | Where-Object { $_ })
if ($patterns.Count) { $title += ", only $($patterns -join ', ')" }
if ($Ignored) { $title += ', the ignored ones' }
function Test-Asked([string]$Name) { [bool]@($patterns | Where-Object { $Name -like $_ }).Count }
$needed = @($chosen | Where-Object { $starts.ContainsKey($_) } | ForEach-Object { $starts[$_] } | Select-Object -Unique)
# Every call names the same crates, whichever tests it asks for: with others, cargo would build the
# dependencies once more with other features.
$selection = @(@($chosen) + @($needed) | Select-Object -Unique | ForEach-Object { '-p'; $_ })

$parts = [Collections.Generic.List[hashtable]]::new()
if ($needed.Count) {
    # Together with a test of a crate, cargo builds the programs of that crate. The smallest does.
    $smallest = foreach ($crate in $needed) { (Get-Target $crate 'test' | Sort-Object { (Get-Item -LiteralPath $_['src_path']).Length } | Select-Object -First 1)['name'] }
    $parts.Add(@{ Title = "programs of $($needed -join ', ')"; Arguments = @('--no-run'); Tests = @($smallest) })
}
$units = @()
if (-not $patterns.Count) {
    if (@($chosen | Where-Object { @(Get-Target $_ 'lib').Count }).Count) { $units += '--lib' }
    if (@($chosen | Where-Object { @(Get-Target $_ 'bin').Count }).Count) { $units += '--bins' }
}
if ($units.Count) { $parts.Add(@{ Title = 'unit tests'; Arguments = $units; Tests = @() }) }
$heavy = @($groups.Values | ForEach-Object { $_ })
$seen = [Collections.Generic.HashSet[string]]::new()
$part = $null; $load = 0
foreach ($crate in $chosen) {
    foreach ($test in Get-Target $crate 'test') {
        if ($patterns.Count -and -not (Test-Asked $test['name'])) { continue }
        # A name that several crates use is built for all of them at once.
        if (-not $seen.Add($test['name'])) { continue }
        $weight = if ($heavy -contains $crate) { 3 } else { 1 }
        if (-not $part -or $load + $weight -gt $partSize) { $part = @{ Title = ''; Arguments = @(); Tests = @(); Crates = @() }; $parts.Add($part); $load = 0 }
        $part.Tests += $test['name']; $load += $weight
        if ($part.Crates -notcontains $crate) { $part.Crates += $crate; $part.Title = "tests of $($part.Crates -join ', ')" }
    }
}
if ($patterns.Count -and -not $seen.Count) {
    $none = "no test program of $($chosen -join ', ') is called $($patterns -join ' or ')"
    $others = @($targetsOf.Keys | Where-Object { @(Get-Target $_ 'test' | Where-Object { Test-Asked $_['name'] }).Count })
    if (-not $AllGroups -or -not $others.Count) { Stop-With $none }
    "Nothing to do here: $none; $($others -join ', ') has one."
    exit 0
}
if ($units -contains '--lib') { $parts.Add(@{ Title = 'examples in the documentation'; Arguments = @('--doc'); Tests = @() }) }

# --- Running cargo and reading along -----------------------------------------------------------------

$output = Join-Path $target 'ci-output'
if (Test-Path -LiteralPath $output) { Remove-Item -LiteralPath $output -Recurse -Force }
[void][IO.Directory]::CreateDirectory($output)
$total = @{ passed = 0; failed = 0; ignored = 0 }
$red = [ordered]@{}                    # what failed -> the names of its failed tests
$details = [Collections.Generic.List[string]]::new()    # what failed, with its messages
$notChecked = [Collections.Generic.HashSet[string]]::new()
$times = [Collections.Generic.List[object]]::new()

# One call of cargo. Prints and logs its output, counts, and returns what the caller has to know.
function Invoke-Cargo([string[]]$Arguments, [IO.StreamWriter]$Log) {
    # The messages of cargo and the output of the test programs go through one pipe, so that they
    # arrive in the order they were written: a failed test belongs to the program named before it.
    $start = [Diagnostics.ProcessStartInfo]::new()
    if ($IsWindows) {
        $start.FileName = $env:ComSpec
        $start.Arguments = "/d /s /c `"`"$cargoFile`" $($Arguments -join ' ') 2>&1`""
    } else {
        $start.FileName = '/bin/sh'
        foreach ($argument in @('-c', 'exec "$0" "$@" 2>&1', $cargoFile) + $Arguments) { $start.ArgumentList.Add($argument) }
    }
    $start.WorkingDirectory = $PWD.ProviderPath
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = $utf8
    $state = @{ Code = -1; Hung = ''; Late = $false; Ran = @(); BrokenTests = @(); BrokenElse = @(); Red = $false }
    $program = @{ Name = ''; Failed = @(); Said = [Collections.Generic.List[string]]::new(); Clock = [Diagnostics.Stopwatch]::new() }
    $compiler = [Collections.Generic.List[string]]::new()
    $process = [Diagnostics.Process]::Start($start)
    $next = $process.StandardOutput.ReadLineAsync()
    $quiet = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        if ($Minutes -gt 0 -and $clock.Elapsed.TotalMinutes -gt $Minutes) { $process.Kill($true); $state.Late = $true; break }
        if (-not $next.Wait(2000)) {
            # A program that a test left behind can hold the output open after cargo has ended.
            if ($process.HasExited -and $quiet.Elapsed.TotalSeconds -gt 10) { break }
            if ($quiet.Elapsed.TotalMinutes -lt $QuietMinutes) { continue }
            $process.Kill($true)
            $state.Hung = if ($program.Name) { $program.Name } else { 'the build' }
            break
        }
        $line = $next.Result
        if ($null -eq $line) { break }
        $next = $process.StandardOutput.ReadLineAsync()
        $quiet.Restart()
        [Console]::Out.WriteLine($line)
        $Log.WriteLine($line)

        if ($line -match '^ +(?:Running (?<what>.+) \(.*?(?<file>[^\\/]+)-[0-9a-f]{16}(?:\.exe)?\)|(?<what>Doc-tests (?<file>\S+)))$') {
            $file = $Matches['file']; $what = $Matches['what'].Replace('\', '/')
            if ($program.Name) { $times.Add([pscustomobject]@{ Name = $program.Name; Seconds = $program.Clock.Elapsed.TotalSeconds }) }
            $program.Name = if ($what.StartsWith('unittests ')) { "$file, unit tests in $($what.Substring(10))" } else { $what }
            $program.Failed = @()
            $program.Said.Clear()
            $program.Clock.Restart()
            $state.Ran += $file
        } elseif ($line -match '^error: (?:test|doctest) failed, to rerun pass `(.+)`') {
            $red["cargo test $($Matches[1])"] = $program.Failed
            $state.Red = $true
            # The test harness repeats the messages of the failed tests after "failures:". Without that
            # line, as after a crash, the last lines tell most.
            $from = $program.Said.IndexOf('failures:')
            if ($from -lt 0) { $from = [Math]::Max(0, $program.Said.Count - 80) }
            $details.Add(''); $details.Add("===== cargo test $($Matches[1])")
            $details.AddRange($program.Said.GetRange($from, $program.Said.Count - $from))
        } elseif ($line -match '^error: could not compile `(.+?)` \((.+)\)') {
            $crate = $Matches[1]; $unit = $Matches[2]
            if ($unit -match '^test "(.+)"$') { $state.BrokenTests += $Matches[1] } else { $state.BrokenElse += $unit }
            $state.Red = $true
            if (-not $red.Contains("does not compile: $crate ($unit)")) {
                $details.Add(''); $details.Add("===== does not compile: $crate ($unit)")
                $details.AddRange($compiler)
            }
            $red["does not compile: $crate ($unit)"] = @()
            $compiler.Clear()
        } elseif (-not $program.Name) {
            if ($line -notmatch '^ +(?:Compiling|Checking|Fresh|Dirty|Finished|Executable|Blocking|Locking) ') { $compiler.Add($line) }
        } else {
            $program.Said.Add($line)
            if ($line -match '^(?:test|check) (.+) \.\.\. FAILED') { $program.Failed += $Matches[1] }
            elseif ($line -match '^(?:test )?result: (?:ok\. |FAILED\. )?(\d+) passed; (\d+) failed; (\d+) (?:ignored|skipped)') {
                $total.passed += [int]$Matches[1]; $total.failed += [int]$Matches[2]; $total.ignored += [int]$Matches[3]
            } elseif ($line -match '\bNOT CHECKED: (.+)$') { [void]$notChecked.Add("$($program.Name): $($Matches[1])") }
        }
    }
    if ($program.Name) { $times.Add([pscustomobject]@{ Name = $program.Name; Seconds = $program.Clock.Elapsed.TotalSeconds }) }
    [void]$process.WaitForExit(30000)
    if ($state.Hung) {
        $details.Add(''); $details.Add("===== printed nothing for $QuietMinutes minutes and was ended: $($state.Hung)")
        $details.AddRange($program.Said.GetRange([Math]::Max(0, $program.Said.Count - 80), [Math]::Min(80, $program.Said.Count)))
    }
    $state.Code = if ($state.Hung -or $state.Late) { 1 } else { $process.ExitCode }
    $process.Dispose()
    return $state
}

# Deletes the programs of `Tests` that lie in the build folder.
function Remove-Program([string[]]$Tests) {
    if (-not $Tests.Count) { return }
    $names = @($Tests | ForEach-Object { [regex]::Escape($_.Replace('-', '_')) }) -join '|'
    $pattern = [regex]::new("^(?:$names)-[0-9a-f]{16}(?:\.exe|\.pdb|\.d)?`$")
    Get-ChildItem -LiteralPath (Join-Path $target 'debug/deps') -File -ErrorAction Ignore | Where-Object { $pattern.IsMatch($_.Name) } | Remove-Item -Force -ErrorAction Ignore
}

# --- The parts, one after the other ----------------------------------------------------------------

$clock = [Diagnostics.Stopwatch]::StartNew()
$common = @('test', '--locked', '--offline', '--no-fail-fast')
$toTests = @(if ($Ignored) { '--', '--ignored' })
$number = 0
$late = ''
$everythingBuilt = $true
foreach ($part in $parts) {
    $number++
    $free = [IO.DriveInfo]::new($PWD.ProviderPath).AvailableFreeSpace / 1GB
    $headline = 'Part {0} of {1}: {2} ({3:N1} GB free, {4:N0} min so far)' -f $number, $parts.Count, $part.Title, $free, $clock.Elapsed.TotalMinutes
    if ($onGitHub) { "::group::$headline" } else { "=== $headline" }
    $logFile = Join-Path $output ('part-{0:00}.log' -f $number)
    $log = [IO.StreamWriter]::new($logFile, $false, $utf8)
    $known = $red.Count
    $left = @($part.Tests)
    try {
        do {
            $again = $false
            $filters = @($left | ForEach-Object { '--test'; $_ })
            $words = $common + $part.Arguments + $selection + $filters + $toTests
            $log.WriteLine("> cargo $($words -join ' ')")
            $run = Invoke-Cargo $words $log
            if ($run.BrokenTests.Count -or $run.BrokenElse.Count -or $run.Late) { $everythingBuilt = $false }
            if ($run.Late) { $late = "part $number ($($part.Title)), not finished" }
            elseif ($run.Hung) {
                $red["printed nothing for $QuietMinutes minutes and was ended: $($run.Hung)"] = @()
                # Those before it have run, and it would hang again.
                $left = @($left | Where-Object { $run.Ran -notcontains $_.Replace('-', '_') })
                $again = $left.Count -gt 0 -and $run.Ran.Count -gt 0
            } elseif ($run.BrokenTests.Count -and -not $run.BrokenElse.Count) {
                # As long as one of them does not compile, cargo runs none.
                $left = @($left | Where-Object { $run.BrokenTests -notcontains $_ })
                $again = $left.Count -gt 0
            } elseif ($run.Code -and -not $run.Red) { $red["cargo ended with $($run.Code) in part $number ($($part.Title))"] = @() }
        } while ($again)
    } finally { $log.Dispose() }
    Remove-Program $part.Tests
    if ($late) {
        $rest = @($parts | Select-Object -Skip $number | ForEach-Object { if ($_.Tests.Count) { "$($_.Title): $($_.Tests -join ', ')" } else { $_.Title } })
        $red["the $Minutes minutes were over before everything had run"] = @($late) + $rest
        $details.Add(''); $details.Add("===== did not run, the $Minutes minutes were over"); $details.AddRange([string[]](@($late) + $rest))
    }
    if ($onGitHub) { '::endgroup::' }
    if ($red.Count -eq $known) { Remove-Item -LiteralPath $logFile }
    foreach ($what in @($red.Keys) | Select-Object -Skip $known) {
        $text = "$what$(if (@($red[$what]).Count) { ": $(@($red[$what]) -join ', ')" })"
        if ($onGitHub) { "::error title=Failed::$text" } else { "FAILED  $text" }
    }
    if ($late) { break }
}

# --- The result ------------------------------------------------------------------------------------

$lines = [Collections.Generic.List[string]]::new()
$system = if ($IsWindows) { 'Windows' } elseif ($IsMacOS) { 'macOS' } else { 'Linux' }
$lines.Add("### Tests: $title on $system")
$lines.Add('')
$lines.Add("$($total.passed) passed, $($total.failed) failed, $($total.ignored) ignored; $($parts.Count) parts, $([int]$clock.Elapsed.TotalMinutes) minutes.")
if ($red.Count) {
    $lines.Add(''); $lines.Add('**Failed**'); $lines.Add('')
    foreach ($what in $red.Keys) {
        $lines.Add("- ``$what``")
        foreach ($name in $red[$what]) { $lines.Add("  - ``$name``") }
    }
}
if ($notChecked.Count) {
    $lines.Add(''); $lines.Add("**Not checked on this computer** ($($notChecked.Count))"); $lines.Add('')
    foreach ($text in $notChecked | Sort-Object | Select-Object -First 40) { $lines.Add("- $text") }
    if ($notChecked.Count -gt 40) { $lines.Add('- ...') }
}
$slow = @($times | Sort-Object Seconds -Descending | Select-Object -First 10 | Where-Object Seconds -ge 30)
if ($slow.Count) {
    $lines.Add(''); $lines.Add('**Slowest test programs**'); $lines.Add('')
    foreach ($entry in $slow) { $lines.Add(('- {0:N0} s: {1}' -f $entry.Seconds, $entry.Name)) }
}
if ($env:GITHUB_STEP_SUMMARY) { [IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY, ($lines -join "`n") + "`n", $utf8) }
if ($env:GITHUB_OUTPUT) { [IO.File]::AppendAllText($env:GITHUB_OUTPUT, "built=$("$everythingBuilt".ToLowerInvariant())`n", $utf8) }
''
$lines
if (-not $red.Count) { exit 0 }

[IO.File]::WriteAllText((Join-Path $output 'failed.txt'), ((@($lines) + @($details)) -join "`n") + "`n", $utf8)
# A failed comparison leaves the new picture and the difference in the temporary folder.
$temporary = Join-Path $target 'tmp'
$room = 50MB
foreach ($picture in Get-ChildItem -LiteralPath $temporary -Recurse -File -ErrorAction Ignore | Where-Object Name -Match '\.(new|diff)\.png$' | Sort-Object Name) {
    if (($room -= $picture.Length) -lt 0) { 'There are more pictures than fit.'; break }
    [void][IO.Directory]::CreateDirectory((Join-Path $output 'pictures'))
    $place = Join-Path $output 'pictures' $picture.Name
    if (-not (Test-Path -LiteralPath $place)) { Copy-Item -LiteralPath $picture.FullName -Destination $place }
}
exit 1
