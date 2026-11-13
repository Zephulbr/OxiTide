# Pester-free tests for scripts/lib/identity.ps1.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/lib/identity.test.ps1
#
# Every path is under a fresh temp directory; the real %APPDATA% is never read
# or written. The agreement check compares this module's table with
# identity.mjs, whose Node test compares that table with identity.rs.

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "identity.ps1")

$mjs = Join-Path $PSScriptRoot "identity.mjs"
$temp = Join-Path ([IO.Path]::GetTempPath()) ("oxitide-identity-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $temp | Out-Null

$script:passed = 0
$script:failed = 0

function Assert-Equal {
    param($Actual, $Expected, [string]$Label = "")
    if ($Actual -cne $Expected) {
        $where = if ($Label) { " for $Label" } else { "" }
        throw "expected '$Expected'$where, got '$Actual'"
    }
}

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw $Message }
}

function Assert-Throws {
    param([scriptblock]$Body, [string]$Pattern)
    $message = $null
    try {
        & $Body | Out-Null
    } catch {
        $message = $_.Exception.Message
    }
    if ($null -eq $message) { throw "expected a terminating error matching '$Pattern'" }
    if ($message -notmatch $Pattern) {
        throw "expected a message matching '$Pattern', got '$message'"
    }
}

function Invoke-TestCase {
    param([string]$Name, [scriptblock]$Body)
    try {
        & $Body
        $script:passed++
        Write-Host "ok   $Name"
    } catch {
        $script:failed++
        Write-Host "FAIL $Name"
        Write-Host "     $($_.Exception.Message)"
    }
}

try {
    $appData = Join-Path $temp "AppData\Roaming"
    New-Item -ItemType Directory -Force -Path $appData | Out-Null
    $preview = Get-OxiTideIdentity -Identity preview -AppDataRoot $appData
    $release = Get-OxiTideIdentity -Identity release -AppDataRoot $appData
    $fakeExe = Join-Path $temp "fake.exe"
    Set-Content -LiteralPath $fakeExe -Value "not an executable" -Encoding ASCII

    Invoke-TestCase "a preview derives the preview data root and its subdirectories" {
        Assert-Equal $preview.DataRoot (Join-Path $appData "OxiTide Preview") "data root"
        Assert-Equal $preview.ConfigDir (Join-Path $appData "OxiTide Preview\config") "config dir"
        Assert-Equal $preview.CacheDir (Join-Path $appData "OxiTide Preview\config\cache") "cache dir"
        Assert-Equal $preview.LogsDir (Join-Path $appData "OxiTide Preview\logs") "logs dir"
        Assert-Equal $preview.LogPrefix "oxitide-preview" "log prefix"
        Assert-Equal $preview.RemotePort 47821 "remote port"
        Assert-Equal $preview.ExeName "oxitide-app.exe" "exe name"
        Assert-Equal $preview.ProcessName "oxitide-app" "process name"
    }

    Invoke-TestCase "a release derives the 1.x data root and its subdirectories" {
        Assert-Equal $release.DataRoot (Join-Path $appData "OxiTide") "data root"
        Assert-Equal $release.ConfigDir (Join-Path $appData "OxiTide\config") "config dir"
        Assert-Equal $release.CacheDir (Join-Path $appData "OxiTide\config\cache") "cache dir"
        Assert-Equal $release.LogsDir (Join-Path $appData "OxiTide\logs") "logs dir"
        Assert-Equal $release.LogPrefix "oxitide" "log prefix"
        Assert-Equal $release.RemotePort 47820 "remote port"
    }

    Invoke-TestCase "the release root is never what a preview derives" {
        Assert-True ($preview.DataRoot -ne $release.DataRoot) "the two data roots are equal"
        Assert-True (-not $preview.DataRoot.EndsWith("\OxiTide")) "the preview root ends with the release leaf"
    }

    Invoke-TestCase "the PowerShell table agrees with identity.mjs" {
        $node = Get-Command node -ErrorAction SilentlyContinue
        if (-not $node) { throw "node is required to compare against identity.mjs" }
        $raw = & node $mjs --json --appdata $appData
        if ($LASTEXITCODE -ne 0) { throw "node identity.mjs exited $LASTEXITCODE" }
        $npm = ($raw -join "`n") | ConvertFrom-Json
        foreach ($name in @("preview", "release")) {
            $ps = Get-OxiTideIdentity -Identity $name -AppDataRoot $appData
            $other = $npm.PSObject.Properties[$name].Value
            foreach ($pair in @(
                @("ProductName", "productName"),
                @("Identifier", "identifier"),
                @("ProjectDirsName", "projectDirsName"),
                @("KeyringService", "keyringService"),
                @("RemotePort", "remotePort"),
                @("LogPrefix", "logPrefix"),
                @("MprisBusSuffix", "mprisBusSuffix"),
                @("DataRoot", "dataRoot"),
                @("ConfigDir", "configDir"),
                @("CacheDir", "cacheDir"),
                @("LogsDir", "logsDir"),
                @("ExeName", "exeName"),
                @("ProcessName", "processName")
            )) {
                Assert-Equal $ps.($pair[0]) $other.($pair[1]) "$name.$($pair[0])"
            }
        }
    }

    Invoke-TestCase "a missing APPDATA is refused" {
        Assert-Throws { Get-OxiTideIdentity -Identity preview -AppDataRoot "" } "APPDATA is not set"
    }

    Invoke-TestCase "the real reader never runs the exe and reports no product name for a plain file" {
        Assert-Equal (Get-OxiTideExeProductName -Exe $fakeExe) "" "product name"
    }

    $previewRoot = Join-Path $appData "OxiTide Preview"
    $releaseRoot = Join-Path $appData "OxiTide"
    New-Item -ItemType Directory -Force -Path $previewRoot, $releaseRoot | Out-Null
    $readsPreview = { param($path) "OxiTide Preview" }
    $readsRelease = { param($path) "OxiTide" }
    $readsNothing = { param($path) "" }

    Invoke-TestCase "the guard accepts the right folder and the right exe" {
        $target = Assert-OxiTideTarget -Identity $preview -DataRoot $preview.DataRoot -Exe $fakeExe -VersionInfoReader $readsPreview
        Assert-Equal $target.DataRoot $preview.DataRoot "data root"
        Assert-Equal $target.ExeProductName "OxiTide Preview" "exe product name"
    }

    Invoke-TestCase "the guard accepts the right folder with another case and a trailing slash" {
        $odd = $preview.DataRoot.ToUpperInvariant() + "\"
        $target = Assert-OxiTideTarget -Identity $preview -DataRoot $odd -Exe $fakeExe -VersionInfoReader $readsPreview
        Assert-True ($null -ne $target) "the guard returned no target"
    }

    Invoke-TestCase "the guard refuses the release folder for a preview" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $preview -DataRoot $releaseRoot -Exe $fakeExe -VersionInfoReader $readsPreview
        } "not the preview data root"
    }

    Invoke-TestCase "the guard refuses a folder that belongs to neither identity" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $preview -DataRoot (Join-Path $temp "elsewhere") -Exe $fakeExe -VersionInfoReader $readsPreview
        } "not the preview data root"
    }

    Invoke-TestCase "the guard refuses a missing exe" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $preview -DataRoot $preview.DataRoot -Exe (Join-Path $temp "missing.exe") -VersionInfoReader $readsPreview
        } "app binary not found"
    }

    Invoke-TestCase "the guard refuses an exe without a product name" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $preview -DataRoot $preview.DataRoot -Exe $fakeExe -VersionInfoReader $readsNothing
        } "cannot read the product name"
    }

    Invoke-TestCase "the guard refuses the other identity's exe" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $preview -DataRoot $preview.DataRoot -Exe $fakeExe -VersionInfoReader $readsRelease
        } "is 'OxiTide', not 'OxiTide Preview'"
    }

    Invoke-TestCase "the release identity needs -ConfirmRelease" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $release -DataRoot $release.DataRoot -Exe $fakeExe -VersionInfoReader $readsRelease
        } "ConfirmRelease"
    }

    Invoke-TestCase "the release identity needs -ConfirmRelease without an exe too" {
        Assert-Throws {
            Assert-OxiTideTarget -Identity $release -DataRoot $release.DataRoot
        } "ConfirmRelease"
    }

    Invoke-TestCase "the release identity passes with -ConfirmRelease and the right exe" {
        $target = Assert-OxiTideTarget -Identity $release -DataRoot $release.DataRoot -Exe $fakeExe -VersionInfoReader $readsRelease -ConfirmRelease
        Assert-Equal $target.DataRoot $release.DataRoot "data root"
        Assert-Equal $target.ExeProductName "OxiTide" "exe product name"
    }
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host ""
Write-Host "$($script:passed) passed, $($script:failed) failed"
if ($script:failed -gt 0) { exit 1 }
