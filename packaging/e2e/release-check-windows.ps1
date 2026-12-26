# Check a published Midna for Windows on a clean machine, one step at a time:
#   powershell -File packaging/e2e/release-check-windows.ps1 install -Zip Midna-0.2.0-windows-x86_64.zip -Version 0.2.0
#
#   install    unzip it and run `midna-app.exe --install`
#   signed-in  after a real sign-in: midnad runs, and nobody opened the app
#   claude     open the app and a terminal running the real Claude Code, installed here and pointed
#              at stub-claude-api.ps1, and watch midna follow its turn from its hooks
#   owner      the app makes an owner-only call; a renamed copy started from a terminal can't
#   update     the app updates itself to -Version from the feed it was built with, keeping the
#              terminals. Install an older build first (check-release-windows.yml makes one).
#   uninstall  run the Settings > Apps uninstall command
#
# install-check-windows.ps1 checks every entry the install makes and the uninstall removes, on every
# build before it's published. This checks what needs the published release, a real agent or a real
# sign-in. It works in Windows PowerShell 5.1, which a clean Windows has.
#
# It installs the real Midna and writes this user's Claude Code config, so it only runs on a
# throwaway machine: CI must be set, or -Throwaway given.
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('install', 'signed-in', 'claude', 'owner', 'update', 'uninstall')][string]$Step,
    [Parameter(Mandatory)][string]$Version,
    [string]$Zip,
    # Where the screenshots go.
    [string]$Shots = (Join-Path ([IO.Path]::GetTempPath()) 'midna-shots'),
    [switch]$Throwaway
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$install = "$env:LOCALAPPDATA\Programs\Midna"
$app = "$install\midna-app.exe"
$midnaHome = "$env:LOCALAPPDATA\com.mrgnhnt.midna"
$cli = "$env:USERPROFILE\.local\bin\midna.exe"
$appsKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.mrgnhnt.midna'
$work = Join-Path ([IO.Path]::GetTempPath()) 'midna-release-check'
$stubPort = 8765

if (-not ($env:CI -or $Throwaway)) { throw 'This installs and removes the real Midna. It only runs on CI, or with -Throwaway.' }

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
# Run a program and return its exit code. Not Start-Process -Wait: that also waits for what the
# program started, and midnad keeps running.
function Run([string]$exe, [string]$arguments) {
    $p = Start-Process $exe $arguments -PassThru
    $null = $p.Handle # keeps ExitCode readable after it exits
    if (-not $p.WaitForExit(120000)) { throw "FAIL $exe $arguments is still running after 2 minutes" }
    $p.ExitCode
}
# The midna command's answer. 5.1 turns a native program's stderr into errors that would end the
# script, and a command that finds no midnad yet says so there.
function Midna {
    $ErrorActionPreference = 'Continue'
    $out = & $cli @args 2>$null | Out-String
    if ($LASTEXITCODE -eq 0) { $out.Trim() }
}
function Midna-Json {
    $out = Midna @args --json
    if ($out) { $out | ConvertFrom-Json }
}
function Open-Terminal {
    $id = Midna open @args
    Check "midna open gives a terminal ($id)" ($id -match '^\w+$')
    $id
}
function App-Process {
    Get-Process midna-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $app -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
}
function Open-App {
    if (-not (App-Process)) {
        # The first-run setup covers the terminals, so count it as done.
        if (-not (Test-Path "$midnaHome\app-state.json")) {
            [IO.File]::WriteAllText("$midnaHome\app-state.json", '{"onboarding":{"finished":true,"later":[],"passed":[]}}')
        }
        Start-Process $app
    }
    Wait-For 'the app''s window is open' 60 { App-Process }
}
function Shot([string]$name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $folder = (New-Item -ItemType Directory -Force $Shots).FullName
    Start-Sleep 2 # let the window draw
    $area = [Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $image.Save((Join-Path $folder "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    Write-Host "      screenshot: $name.png"
}

function Step-Install {
    Check 'no Midna is here yet' (-not ((Test-Path $install) -or (Test-Path $midnaHome) -or (Test-Path $appsKey)))
    Expand-Archive $Zip "$work\unzipped"
    Check '--install exits 0' ((Run "$work\unzipped\Midna\midna-app.exe" '--install') -eq 0)
    # The rest must come from the installed copy alone.
    Remove-Item -Recurse -Force "$work\unzipped"
    Check "Settings > Apps lists $Version" ((Get-ItemProperty $appsKey).DisplayVersion -eq $Version)
    $login = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').Midna
    Check "signing in runs $login" ($login -eq "`"$app`" --start-daemon")
    Wait-For "midnad $Version is running" 30 { (Midna-Json info).version -eq $Version }
}

function Step-SignedIn {
    $explorer = Get-Process explorer | Sort-Object StartTime | Select-Object -First 1
    Wait-For "midnad $Version is running" 120 { (Midna-Json info).version -eq $Version }
    $daemon = Get-Process midnad
    Check "it started after signing in ($($explorer.StartTime.ToString('T')), then $($daemon.StartTime.ToString('T')))" ($daemon.StartTime -gt $explorer.StartTime)
    Check 'nobody opened the app' (-not (Get-Process midna-app -ErrorAction SilentlyContinue))
    Shot 'signed-in'
}

function Step-Claude {
    # The way Anthropic's docs install it, for this user.
    if (-not (Get-Command claude -ErrorAction SilentlyContinue) -and -not (Test-Path "$env:USERPROFILE\.local\bin\claude.exe")) {
        Invoke-RestMethod https://claude.ai/install.ps1 | Invoke-Expression
    }
    $claude = "$env:USERPROFILE\.local\bin\claude.exe"
    Check "Claude Code is installed: $(& $claude --version)" (Test-Path $claude)

    # What a person's first run answers: the theme, the key and this folder's trust.
    $project = "$work\project"
    New-Item -ItemType Directory -Force $project, "$env:USERPROFILE\.claude" | Out-Null
    $key = 'sk-ant-stub-0000000000000000000000000000'
    $utf8 = New-Object Text.UTF8Encoding $false
    [IO.File]::WriteAllText("$env:USERPROFILE\.claude\settings.json", (ConvertTo-Json @{
        env = @{ ANTHROPIC_BASE_URL = "http://localhost:$stubPort"; ANTHROPIC_API_KEY = $key; CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC = '1'; DISABLE_AUTOUPDATER = '1' }
    }), $utf8)
    [IO.File]::WriteAllText("$env:USERPROFILE\.claude.json", (ConvertTo-Json -Depth 5 @{
        hasCompletedOnboarding = $true; theme = 'dark'
        customApiKeyResponses = @{ approved = @($key.Substring($key.Length - 20)); rejected = @() }
        projects = @{ ($project -replace '\\', '/') = @{ hasTrustDialogAccepted = $true } }
    }), $utf8)

    $stub = Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\stub-claude-api.ps1`" -Port $stubPort" -WindowStyle Hidden -PassThru -RedirectStandardOutput "$work\stub.txt"
    try {
        Open-App
        $id = Open-Terminal --agent claude --name claude-check --cwd $project --prompt 'What does the stub say?'
        $null = Midna focus $id
        Wait-For 'midna shows Claude working' 90 { (Midna-Json get $id).status.state -eq 'working' }
        Shot 'claude-working'
        Wait-For 'then done' 90 { (Midna-Json get $id).status.state -in 'done', 'idle' }
        Check 'Claude shows the stub''s answer' ((Midna read $id --screen) -match '40217')
        Shot 'claude-done'
        # Only Claude's own hooks tell midna the prompt's words and the conversation's id.
        $explained = Midna explain $id
        Write-Host $explained
        Check 'the state came from Claude''s hooks' ($explained -match 'agent\.prompt_submitted.*What does the stub say' -and (Midna-Json get $id).agent_info.conversation_id)
    } catch {
        if ($id) { Write-Host (Midna read $id --screen) }
        Get-Content "$work\stub.txt" -ErrorAction SilentlyContinue | Write-Host
        throw
    } finally {
        $stub | Stop-Process -Force -ErrorAction SilentlyContinue
    }
}

function Step-Owner {
    Open-App
    # Only the owner's app may report the updater's state (updates.report), and it does on connecting.
    Wait-For 'the installed app is accepted on an owner-only call' 60 { (Midna-Json updates).reported_at }
    $setting = 'agents.may_force_close'
    Check "$setting is off" ((Midna-Json settings get $setting).value -eq $false)

    New-Item -ItemType Directory -Force "$work\copy" | Out-Null
    Copy-Item $cli "$work\copy\midna-app.exe"
    $said = "$work\copy\said.txt"
    Set-Content "$work\copy\try.ps1" @"
`$ErrorActionPreference = 'Continue'
Set-Location '$work\copy'
`$role = (.\midna-app.exe info --json | ConvertFrom-Json).role
`$answer = .\midna-app.exe settings set $setting true --no-wait 2>&1 | Out-String
"role=`$role exit=`$LASTEXITCODE `$answer" | Tee-Object '$said.new'
Move-Item '$said.new' '$said'
Start-Sleep 300
"@
    $id = Open-Terminal --name renamed-copy '--' powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "$work\copy\try.ps1"
    $null = Midna focus $id
    Wait-For 'the renamed copy ran in it' 60 { Test-Path $said }
    $text = (Get-Content $said -Raw).Trim()
    Write-Host "      $text"
    Shot 'renamed-copy-refused'
    Check 'midnad takes it for an agent' ($text -match '^role=agent ')
    Check 'it is refused the owner-only call' ($text -match 'exit=1 ' -and $text -match 'human only|human-only|asked the human')
    Check "$setting is still off" ((Midna-Json settings get $setting).value -eq $false)
}

function Step-Update {
    $old = (Midna-Json info).version
    Check "an older build is installed ($old)" ($old -ne $Version)
    $channel = Midna-Json settings get updates.channel
    Check "updates.channel is at its default ($($channel.value))" ($channel.value -eq $channel.default)
    $id = Open-Terminal --name before-the-update '--' powershell.exe -NoLogo -NoProfile -Command 'Write-Output (40000 + 217); Start-Sleep 3000'
    $shell = (Midna-Json get $id).pid
    Open-App
    $null = Midna focus $id
    $before = App-Process
    Wait-For "the app found $Version by itself and has it ready" 300 {
        $u = Midna-Json updates
        if ($u.state -eq 'error') { throw "FAIL the update: $($u.error)" }
        $u.state -eq 'ready' -and $u.available_version -eq $Version
    }
    Shot 'update-ready'

    # Press "Update ready - restart to apply" in the status bar, by its accessibility id.
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $window = [Windows.Automation.AutomationElement]::FromHandle($before.MainWindowHandle)
    $named = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::AutomationIdProperty), 'update-ready'
    $button = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $named)
    Check 'the window offers it' ($null -ne $button)
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()

    Wait-For 'the old app quit' 60 { $before.HasExited }
    Wait-For 'the new one opened its window' 120 { App-Process }
    # The app brings its entry up to date as it starts, which its window can beat.
    Wait-For "Settings > Apps lists $Version" 30 { (Get-ItemProperty $appsKey).DisplayVersion -eq $Version }
    Wait-For "the app says it is $Version, and the newest" 120 { $u = Midna-Json updates; $u.current_version -eq $Version -and $u.state -eq 'up_to_date' }
    Wait-For "midnad is $Version" 120 { (Midna-Json info).version -eq $Version }
    Check "the midna command is $Version" ((Get-FileHash $cli).Hash -eq (Get-FileHash "$install\midna.exe").Hash)
    $now = Midna-Json get $id
    Check 'the terminal opened before it still runs the same process' ($now.pid -eq $shell -and (Get-Process -Id $shell -ErrorAction SilentlyContinue))
    Check 'and still shows what it printed' ((Midna read $id --screen) -match '40217')
    Shot 'updated'
}

function Step-Uninstall {
    $command = (Get-ItemProperty $appsKey).QuietUninstallString
    if ($command -notmatch '^"([^"]+)" (.+)$') { throw "FAIL not a quoted command: $command" }
    Check 'the uninstall command exits 0' ((Run $Matches[1] $Matches[2]) -eq 0)
    Wait-For 'the app folder is gone' 30 { -not (Test-Path $install) }
    Wait-For 'no Midna process is left' 30 { -not (Get-Process midna-app, midnad, midna-pty, midna -ErrorAction SilentlyContinue) }
    Check 'the Settings > Apps entry is gone' (-not (Test-Path $appsKey))
    Check 'nothing runs at sign-in' (-not (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').Midna)
    Check 'the midna command is gone' (-not (Test-Path $cli))
    Shot 'uninstalled'
}

New-Item -ItemType Directory -Force $work | Out-Null
try {
    Write-Host "==> $Step ($Version)"
    switch ($Step) {
        'install' { Step-Install }
        'signed-in' { Step-SignedIn }
        'claude' { Step-Claude }
        'owner' { Step-Owner }
        'update' { Step-Update }
        'uninstall' { Step-Uninstall }
    }
} catch {
    try { Shot "failed-$Step" } catch { Write-Host "no screenshot: $_" }
    foreach ($log in "$midnaHome\app.log", "$midnaHome\midnad.log", "$midnaHome\updates\apply-failed.txt") {
        if (Test-Path $log) { Write-Host "--- $log"; Get-Content $log -Tail 60 | Write-Host }
    }
    Get-Process midna* -ErrorAction SilentlyContinue | Format-Table Id, Name, Path | Out-String | Write-Host
    Write-Host "::error::$_"
    exit 1
}
