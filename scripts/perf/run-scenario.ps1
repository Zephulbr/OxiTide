# Runs a scripted or manual perf scenario N times and then evaluates budgets.
# -Release measures the shipped configuration: the release profile with the UI
# embedded (build it with `npm --prefix ui run app:build:perf`), no Vite.
# -Identity selects the build's identity and data root (default: preview, what
# a plain build of main is); release additionally needs -ConfirmRelease.
# -Release and -Identity are independent: the default app:build:perf on main is
# a release-profile *preview* app.
# The Local scenarios (S1-local, S2-local, S7-mixed, S19 to S23; V2-D42) play a
# generated library on a data root of their own under .superpowers\perf\local, which
# local-run.mjs prepares: the identity's own data is neither read nor written.
param(
    [Parameter(Mandatory = $true)][string]$Scenario,
    [int]$Runs = 5,
    [switch]$Manual,
    [switch]$SkipCheck,
    [switch]$Release,
    [string]$Exe = "",
    [int]$Port = 9222,
    [int]$Minutes = 0,
    # Where the raw JSONL goes; run-corpus.ps1 keeps a second try apart with it.
    [string]$RunsDir = "",
    # The pause between two launches, once the app and its WebView2 are gone.
    [int]$SettleSeconds = 5,
    [ValidateSet("preview", "release")][string]$Identity = "preview",
    [switch]$ConfirmRelease
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\lib\identity.ps1")
$identityInfo = Get-OxiTideIdentity -Identity $Identity
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$perfDir = if ($RunsDir) { $RunsDir } else { Join-Path $root ".superpowers\perf\runs" }
if (-not $Exe) {
    $profile = if ($Release) { "release" } else { "debug" }
    $Exe = "target\$profile\$($identityInfo.ExeName)"
}
if (-not [IO.Path]::IsPathRooted($Exe)) { $Exe = Join-Path $root $Exe }
. (Join-Path $PSScriptRoot "perf-cast.ps1")
$isS18 = $Scenario -eq "S18"
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    $hint = if ($isS18 -and $Release) { $PerfCastBuildHint } elseif ($isS18) { "cargo build -p oxitide-app --features perf-cast" } elseif ($Release) { "npm --prefix ui run app:build:perf" } else { "cargo build -p oxitide-app" }
    throw "app binary not found: $Exe (run $hint)"
}
# S18 casts to a fake device only a `perf-cast` build has.
if ($isS18 -and -not (Test-PerfCastExe $Exe)) {
    $hint = if ($Release) { $PerfCastBuildHint } else { "cargo build -p oxitide-app --features perf-cast" }
    throw "S18 needs an exe built with the perf-cast feature; $Exe is not one (run $hint)"
}

# The app will read and write this identity's data root; refuse to launch it
# when the folder or the executable is of the other identity.
$target = Assert-OxiTideTarget -Identity $identityInfo -DataRoot $identityInfo.DataRoot -Exe $Exe -ConfirmRelease:$ConfirmRelease
$exePath = $target.Exe
New-Item -ItemType Directory -Force -Path $perfDir | Out-Null

function Wait-ForPort([int]$p, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if (Test-NetConnection -ComputerName localhost -Port $p -InformationLevel Quiet -WarningAction SilentlyContinue) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

# WebView2's processes outlive the app by a moment. The next launch must not meet them:
# the debugging port would still be taken, and their exit would be measured with it.
function Wait-ForPortClosed([int]$p, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while (Get-NetTCPConnection -LocalPort $p -State Listen -ErrorAction SilentlyContinue) {
        if ((Get-Date) -ge $deadline) { return $false }
        Start-Sleep -Milliseconds 250
    }
    return $true
}

# Debug builds load the Vite dev server; make sure it is up.
if (-not $Release -and -not (Test-NetConnection -ComputerName localhost -Port 1420 -InformationLevel Quiet -WarningAction SilentlyContinue)) {
    Write-Host "starting Vite on 1420 ..."
    Start-Process -FilePath "npm.cmd" -ArgumentList "--prefix", "ui", "run", "dev" -WorkingDirectory $root -WindowStyle Hidden
    if (-not (Wait-ForPort 1420 60)) { throw "Vite did not start on port 1420" }
}

$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port"

# One launch of the app for scenario $id, its rows in $dir. Sets $script:driverFailed.
function Invoke-PerfRun([string]$id, [string]$dir, [string[]]$extraArgs = @()) {
    $script:driverFailed = $false
    $env:OXITIDE_PERF_DIR = $dir
    $env:OXITIDE_PERF_SCENARIO = $id
    $proc = Start-Process -FilePath $exePath -PassThru
    try {
        if ($Manual) {
            Read-Host "Perform the $id scenario in the app, then press Enter to close it"
        } else {
            $driverArgs = @("$root\scripts\perf\drive.mjs", "--scenario", $id, "--port", "$Port") + $extraArgs
            if ($Minutes -gt 0) { $driverArgs += @("--minutes", "$Minutes") }
            node @driverArgs
            $script:driverFailed = $LASTEXITCODE -ne 0
        }
    } finally {
        # The driver asks the app to quit (perf_quit) so exit work runs; only
        # an app still up after 10 s is killed.
        $quitAt = Get-Date
        if ($proc.WaitForExit(10000)) {
            Write-Host ("app gone {0:n1} s after the driver" -f ((Get-Date) - $quitAt).TotalSeconds)
        } else {
            Write-Warning "app did not exit on its own; killing it"
            & taskkill /PID $proc.Id /T /F | Out-Null
            $proc.WaitForExit(5000) | Out-Null
        }
        if (-not (Wait-ForPortClosed $Port 15)) { Write-Warning "port $Port is still taken 15 s after the app went" }
        Start-Sleep -Seconds $SettleSeconds
    }
}

# --- Local scenarios ----------------------------------------------------------
$localRun = Join-Path $PSScriptRoot "local-run.mjs"
$localArgs = @("--scenario", $Scenario, "--exe", $exePath, "--identity", $identityInfo.Name)
$isLocal = (node $localRun known --scenario $Scenario) -eq "yes"
# Before each run: the library, and the data root the app is pointed at. A path the app
# cannot use ends it (perf.rs), so a mistake here never reaches the identity's data.
function Set-LocalRun {
    $answer = node $localRun before @localArgs
    if ($LASTEXITCODE -ne 0) { throw "$Scenario could not be prepared" }
    $prepared = $answer | ConvertFrom-Json
    if (-not $prepared.dataRoot) { throw "$Scenario has no data root" }
    $env:OXITIDE_PERF_DATA_ROOT = $prepared.dataRoot
    $env:WEBVIEW2_USER_DATA_FOLDER = $prepared.webview
    return $prepared
}

try {
    for ($i = 1; $i -le $Runs; $i++) {
        $extraArgs = @()
        if ($isLocal) {
            $local = Set-LocalRun
            $extraArgs = @("--library", $local.library, "--tracks", "$($local.tracks)")
            if ($local.prepare) {
                Write-Host "indexing the $($local.tracks)-track library for $Scenario ..."
                $prepareDir = Join-Path $root ".superpowers\perf\local\prepare"
                New-Item -ItemType Directory -Force -Path $prepareDir | Out-Null
                Invoke-PerfRun "local-prepare" $prepareDir $extraArgs
                if ($script:driverFailed) { throw "the library could not be indexed" }
                node $localRun prepared @localArgs
                if ($LASTEXITCODE -ne 0) { throw "the prepared data root could not be marked" }
                # Again, for what the scenario itself needs (TIDAL on for S1-local and S2-local).
                $local = Set-LocalRun
            }
        }
        Write-Host "run $i/$Runs ($Scenario)"
        Invoke-PerfRun $Scenario $perfDir $extraArgs
        if ($script:driverFailed) { Write-Warning "driver reported a failure for run $i" }
    }
} finally {
    Remove-Item Env:OXITIDE_PERF_DATA_ROOT, Env:WEBVIEW2_USER_DATA_FOLDER -ErrorAction SilentlyContinue
}

if (-not $SkipCheck) {
    node "$root\scripts\perf\check.mjs" --dir $perfDir --scenario $Scenario
    exit $LASTEXITCODE
}
