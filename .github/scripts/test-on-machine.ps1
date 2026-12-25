#requires -Version 7.4
# Tests runs on another machine with a real SSH server: builds easylabs and its worker and runs
# crates/easylabs-cli/tests/real_machine.rs. Made for a computer of GitHub with Linux, which is the
# other machine as well. The script starts an SSH server of its own there, with a configuration, a
# port and keys made for this one time. It listens on 127.0.0.1 only, lets in one key and nothing
# else, and ends with the tests.
#
#   test-on-machine.ps1 [-Minutes <n>]
#
#   -Minutes  after so long the tests stop (default: no limit)
#
# EasyLabs connects only to a machine whose key the account knows, so the script adds two lines to
# ~/.ssh/known_hosts. That is why it runs on a computer of GitHub only; for a machine of your own,
# the top of the test says what to do.
#
# Exit codes: 0 everything passed, 1 something failed or could not be run. target/ci-output then
# holds what failed (failed.txt) and what the server noted (server.log).
param([double]$Minutes = 0)
Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
# A program that ends with an error stops the script.
$PSNativeCommandUseErrorActionPreference = $true
Set-Location -LiteralPath (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
if (-not $IsLinux -or $env:GITHUB_ACTIONS -ne 'true') { throw 'this script runs on a computer of GitHub with Linux only' }

$folder = Join-Path $PWD 'target/real-machine'
$output = Join-Path $PWD 'target/ci-output'
$onlyForMe = [IO.UnixFileMode]'UserRead, UserWrite, UserExecute'
$server = $null
$code = 1
$why = 'What failed is above.'
try {
    # --- The keys --------------------------------------------------------------------------------
    # The one of the server, the one that may log in, and one that belongs to nobody.
    if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }
    [void][IO.Directory]::CreateDirectory($folder, $onlyForMe)
    foreach ($name in 'host', 'login', 'other') { ssh-keygen -q -t ed25519 -N '' -C $name -f "$folder/$name" }
    $hostKey = [IO.File]::ReadAllText("$folder/host.pub").Trim()
    $otherKey = [IO.File]::ReadAllText("$folder/other.pub").Trim()

    # --- The server ------------------------------------------------------------------------------
    # It starts itself again for every connection and has to be called by its full path for that.
    $program = '/usr/sbin/sshd'
    if (-not (Test-Path -LiteralPath $program)) { sudo apt-get install -y -q --no-install-recommends -o Acquire::Retries=3 openssh-server }
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $listener.Stop()
    # It runs as the ordinary account, without the rights PAM needs, and lets in this account only.
    # Who may write to the folders above the keys does not matter: nobody else gets into $folder.
    [IO.File]::WriteAllLines("$folder/config", [string[]]@(
        "ListenAddress 127.0.0.1:$port"
        "HostKey $folder/host"
        "AuthorizedKeysFile $folder/login.pub"
        'AuthenticationMethods publickey'
        'PasswordAuthentication no'
        'KbdInteractiveAuthentication no'
        'UsePAM no'
        'StrictModes no'
        'DisableForwarding yes'
        'PidFile none'
        'LogLevel VERBOSE'
    ))
    & $program -t -f "$folder/config"
    $server = Start-Process -FilePath $program -ArgumentList '-D', '-f', "$folder/config", '-E', "$folder/server.log" -PassThru

    # --- The machines the account knows ----------------------------------------------------------
    # Under its second name, the server shows another key than the one that is noted. The empty line
    # ends a last line without a line break.
    $known = Join-Path $HOME '.ssh/known_hosts'
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $known), $onlyForMe)
    Add-Content -LiteralPath $known -Value '', "[127.0.0.1]:$port $hostKey", "[localhost]:$port $otherKey"

    $PSNativeCommandUseErrorActionPreference = $false
    $account = [Environment]::UserName
    $login = '-n', '-F', 'none', '-p', "$port", '-i', "$folder/login", '-o', 'IdentitiesOnly=yes', '-o', 'BatchMode=yes', '-o', 'StrictHostKeyChecking=yes', "$account@127.0.0.1", 'true'
    foreach ($attempt in 1..50) {
        ssh @login
        if (-not $LASTEXITCODE -or $server.HasExited) { break }
        Start-Sleep -Milliseconds 200
    }
    if ($LASTEXITCODE) { throw 'nobody can log in to the SSH server' }

    # --- The tests ---------------------------------------------------------------------------------
    $env:EASYLABS_REAL_MACHINE_HOST = '127.0.0.1'
    $env:EASYLABS_REAL_MACHINE_PORT = "$port"
    $env:EASYLABS_REAL_MACHINE_USER = $account
    $env:EASYLABS_REAL_MACHINE_KEY = "$folder/login"
    $env:EASYLABS_REAL_MACHINE_FINGERPRINT = ((ssh-keygen -l -f "$folder/host.pub") -split ' ')[1]
    $env:EASYLABS_REAL_MACHINE_WRONG_NAME = 'localhost'
    $env:EASYLABS_MACHINE_WORKER = Join-Path $PWD 'target/debug/easylabs-worker'
    & (Join-Path $PSScriptRoot 'test-in-parts.ps1') -Group runs -Tests real_machine -Ignored -Minutes $Minutes
    $code = $LASTEXITCODE
} catch {
    $why = "The tests could not be run: $_."
    $why
} finally {
    if ($server -and -not $server.HasExited) { $server.Kill($true) }
}
if (-not $code) { exit 0 }

# --- What failed --------------------------------------------------------------------------------------
[void][IO.Directory]::CreateDirectory($output)
$noted = @()
if (Test-Path -LiteralPath "$folder/server.log") {
    Copy-Item -LiteralPath "$folder/server.log" -Destination $output
    $noted = @(Get-Content -LiteralPath "$folder/server.log" -Tail 40)
}
Add-Content -LiteralPath "$output/failed.txt" -Value (@('', "===== $why The SSH server noted at last:") + $noted)
exit 1
