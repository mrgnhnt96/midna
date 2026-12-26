# Install a Midna for Windows release zip the way a person would, use it, and uninstall it.
#   pwsh packaging/e2e/install-check-windows.ps1 -Zip Midna-0.2.0-windows-x86_64.zip -Version 0.2.0
#
# 1. Unzips it and runs `midna-app.exe --install`: the app's folder, the daemon, the Start menu,
#    Settings > Apps and login entries, and the midna command on the user's Path.
# 2. Ends midnad and runs the login entry's own command, as signing in does: midnad is back.
# 3. Starts the app and waits for its window. midnad takes it for the owner's app, and takes a copy
#    of midna.exe named midna-app.exe for an agent.
# 4. Opens a terminal with the installed midna command and reads what it printed.
# 5. Runs the Settings > Apps uninstall command: everything step 1 added is gone, no Midna process
#    is left, and the home (the person's projects and settings) stays.
#
# It installs the real Midna into this user's profile and then removes it, so it only runs on a
# throwaway machine: CI must be set, and no Midna installed. package-windows.yml runs it on every
# build before a release can publish.
param([Parameter(Mandatory)][string]$Zip, [Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'

$install = "$env:LOCALAPPDATA\Programs\Midna"
$app = "$install\midna-app.exe"
$midnaHome = "$env:LOCALAPPDATA\com.mrgnhnt.midna"
$cli = "$env:USERPROFILE\.local\bin\midna.exe"
$startMenu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Midna.lnk"
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$appsKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.mrgnhnt.midna'
$work = Join-Path ([IO.Path]::GetTempPath()) "midna-install-check-$PID"

if (-not $env:CI) { throw 'This installs and removes the real Midna. It only runs on CI.' }
if ((Test-Path $install) -or (Test-Path $midnaHome) -or (Test-Path $appsKey)) { throw 'Midna is already on this machine.' }

# No message boxes and no taking the front: nobody is there to click.
$env:MIDNA_NO_ACTIVATE = '1'

function Check([string]$what, [bool]$ok) {
    if (-not $ok) { throw "FAIL $what" }
    Write-Host "  ok  $what"
}
function Wait-For([string]$what, [int]$seconds, [scriptblock]$test) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $until) { throw "FAIL $what (waited $seconds s)" }
        Start-Sleep -Milliseconds 250
    }
    Write-Host "  ok  $what"
}
# Run a program, print what it said and return its exit code. Not Start-Process -Wait: that also
# waits for what the program started, and midnad keeps running.
function Run([string]$exe, [string]$arguments) {
    $out = Join-Path $work 'out.txt'; $err = Join-Path $work 'err.txt'
    $p = Start-Process $exe $arguments -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
    $null = $p.Handle # keeps ExitCode readable after it exits
    if (-not $p.WaitForExit(120000)) { throw "FAIL $exe $arguments is still running after 2 minutes" }
    Get-Content $out, $err | ForEach-Object { Write-Host "      $_" }
    $p.ExitCode
}
# A command line as the registry holds it: "C:\...\midna-app.exe" --flag
function Run-Entry([string]$command) {
    if ($command -notmatch '^"([^"]+)" (.+)$') { throw "FAIL not a quoted command: $command" }
    Run $Matches[1] $Matches[2]
}
function Processes([string]$name, [string]$under) {
    @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$under\", 'OrdinalIgnoreCase') })
}
function User-Path { (Get-Item 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
function Login-Entry { (Get-Item $runKey -ErrorAction SilentlyContinue)?.GetValue('Midna') }
function Daemon {
    $json = & $cli info --json 2>$null
    if ($LASTEXITCODE -eq 0) { $json | Out-String | ConvertFrom-Json }
}

New-Item -ItemType Directory $work | Out-Null
$pathBefore = User-Path
try {
    Write-Host "==> Install $(Split-Path -Leaf $Zip)"
    Expand-Archive $Zip "$work\unzipped"
    $unzipped = "$work\unzipped\Midna"
    Check 'the zip holds one Midna folder' (((Get-ChildItem "$work\unzipped").Name -join ',') -eq 'Midna')
    Check '--install exits 0' ((Run "$unzipped\midna-app.exe" '--install') -eq 0)
    Check "the app is in $install" (Test-Path $app)
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($startMenu).TargetPath
    Check 'the Start menu entry starts it' ((Test-Path $startMenu) -and $target -eq $app)
    $entry = Get-ItemProperty $appsKey
    Check "Settings > Apps lists $Version" ($entry.DisplayName -eq 'Midna' -and $entry.DisplayVersion -eq $Version)
    Check 'the login entry starts midnad' ((Login-Entry) -eq "`"$app`" --start-daemon")
    Check 'the midna command is the installed one' ((Get-FileHash $cli).Hash -eq (Get-FileHash "$install\midna.exe").Hash)
    Check 'its folder is on the user Path' (((User-Path) -split ';') -contains (Split-Path $cli))
    # The rest must come from the installed copy alone.
    Remove-Item -Recurse -Force "$work\unzipped"

    Write-Host '==> Sign in'
    Wait-For 'the install started midnad' 30 { Daemon }
    Processes 'midnad' "$midnaHome\bin" | Stop-Process -Force
    Wait-For 'midnad is stopped' 15 { -not (Processes 'midnad' "$midnaHome\bin") }
    Check 'the login entry exits 0' ((Run-Entry (Login-Entry)) -eq 0)
    Wait-For "midnad $Version is running" 30 { (Daemon).version -eq $Version }

    Write-Host '==> Start the app'
    $gui = Start-Process $app -PassThru
    Wait-For 'its window is open' 60 {
        if ($gui.HasExited) { throw "FAIL midna-app exited with $($gui.ExitCode)" }
        $gui.Refresh(); $gui.MainWindowHandle -ne 0
    }

    Write-Host '==> Open a terminal'
    # It prints a sum, so the command line itself never matches.
    $id = (& $cli open --name install-check -- powershell.exe -NoLogo -NoProfile -Command 'Write-Output (40000 + 217); Start-Sleep 300' | Out-String).Trim()
    Check "midna open gives a terminal ($id)" ($LASTEXITCODE -eq 0 -and $id -match '^\w+$')
    Wait-For 'the terminal shows what its program printed' 60 { (& $cli read $id --screen | Out-String) -match '40217' }
    Check 'the terminal keeper holds it' ((Processes 'midna-pty' "$midnaHome\bin").Count -gt 0)
    Check 'the app is still running' (-not $gui.HasExited)

    Write-Host '==> Only the app is the owner'
    # midnad says so in its log when something named midna-app.exe isn't the owner's app.
    $refusals = { @(Get-Content "$midnaHome\midnad.log" | Where-Object { $_ -match "gets an agent's role" }) }
    $record = Get-Content "$midnaHome\app.json" -Raw | ConvertFrom-Json
    Check 'the install recorded the app' ($record.path -eq $app -and $record.version -eq $Version -and $record.sha256 -eq (Get-FileHash $app).Hash)
    Check 'midnad took the app for the owner''s' ((& $refusals).Count -eq 0)
    New-Item -ItemType Directory "$work\copy" | Out-Null
    Copy-Item $cli "$work\copy\midna-app.exe"
    $role = (& "$work\copy\midna-app.exe" call daemon.info | Out-String | ConvertFrom-Json).role
    Check "a renamed copy of midna.exe is an agent ($role)" ($role -eq 'agent')
    Wait-For 'midnad.log says why' 10 { (& $refusals) -match "isn't the installed app" }

    Write-Host '==> Uninstall'
    Check 'the uninstall command exits 0' ((Run-Entry $entry.QuietUninstallString) -eq 0)
    Wait-For 'the app folder is gone' 30 { -not (Test-Path $install) }
    Wait-For 'no Midna process is left' 30 { -not (Get-Process -Name midna-app, midnad, midna-pty, midna -ErrorAction SilentlyContinue) }
    Check 'the Start menu entry is gone' (-not (Test-Path $startMenu))
    Check 'the Settings > Apps entry is gone' (-not (Test-Path $appsKey))
    Check 'the login entry is gone' ($null -eq (Login-Entry))
    Check 'the midna command is gone' (-not (Test-Path $cli))
    # Adding the folder drops a trailing ; (an empty entry), which the uninstall doesn't put back.
    $pathAfter = User-Path
    if ($pathAfter -ne $pathBefore) { Write-Host "      before: $pathBefore"; Write-Host "      after:  $pathAfter" }
    Check 'the user Path has the entries it had' ($pathAfter.TrimEnd(';') -eq $pathBefore.TrimEnd(';'))
    Check 'the home stays' (Test-Path "$midnaHome\state.json")
    Write-Host "Midna $Version installs, runs and uninstalls."
} catch {
    foreach ($log in "$midnaHome\app.log", "$midnaHome\midnad.log") {
        if (Test-Path $log) { Write-Host "--- $log"; Get-Content $log -Tail 60 | Write-Host }
    }
    Get-Process -Name midna* -ErrorAction SilentlyContinue | Format-Table Id, Name, Path | Out-String | Write-Host
    Write-Host "::error::$_"
    exit 1
}
