# Shared identity for the perf and smoke scripts. Mirrors
# crates/oxitide-app/src/identity.rs and the Windows paths config.rs builds
# from it: %APPDATA%\<project dir> is the data root, config.toml,
# session.json, history.jsonl and cache\ live in <root>\config, and the daily
# logs in <root>\logs.
#
# Dot-source this file, then:
#   $app = Get-OxiTideIdentity -Identity preview
#   Assert-OxiTideTarget -Identity $app -DataRoot $app.DataRoot -Exe $exe
#
# The test scripts/lib/identity.test.ps1 keeps this table equal to
# identity.mjs, whose test keeps that one equal to identity.rs.
#
# Windows PowerShell 5.1 only (the perf harness and smoke helpers are Windows
# tools, docs/agents/perf.md). Do not use this file on Linux.

$script:OxiTideIdentityTable = @{
    # ProductName is also the window title: both tauri.conf.json files use it
    # for productName and the window title.
    preview = @{
        Key = "preview"
        ProductName = "OxiTide Preview"
        Identifier = "org.codeberg.zephulbr.oxitide.preview"
        ProjectDirsName = "OxiTide Preview"
        KeyringService = "oxitide-preview"
        RemotePort = 47821
        LogPrefix = "oxitide-preview"
        MprisBusSuffix = "OxiTidePreview"
    }
    release = @{
        Key = "release"
        ProductName = "OxiTide"
        Identifier = "org.codeberg.zephulbr.oxitide"
        ProjectDirsName = "OxiTide"
        KeyringService = "oxitide"
        RemotePort = 47820
        LogPrefix = "oxitide"
        MprisBusSuffix = "OxiTide"
    }
}

# Both identities are built from the same Cargo package, so the binary and
# process names do not change with the identity; only the product name does.
$script:OxiTideExeName = "oxitide-app.exe"
$script:OxiTideProcessName = "oxitide-app"

function ConvertTo-OxiTideFullPath {
    param([Parameter(Mandatory = $true)][string]$Path)
    ([IO.Path]::GetFullPath($Path)).TrimEnd([char[]]@('\', '/'))
}

# The complete identity plus every path the scripts may touch. `AppDataRoot`
# exists so tests can derive from a temp directory; scripts use %APPDATA%.
function Get-OxiTideIdentity {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]
        [ValidateSet("preview", "release")]
        [string]$Identity,
        [string]$AppDataRoot = $env:APPDATA
    )
    if ([string]::IsNullOrWhiteSpace($AppDataRoot)) {
        throw "APPDATA is not set; cannot derive the $Identity data root"
    }
    $table = $script:OxiTideIdentityTable[$Identity]
    $dataRoot = Join-Path $AppDataRoot $table.ProjectDirsName
    $configDir = Join-Path $dataRoot "config"
    $cacheDir = Join-Path $configDir "cache"
    $logsDir = Join-Path $dataRoot "logs"
    [pscustomobject]@{
        Name = $table.Key
        ProductName = $table.ProductName
        Identifier = $table.Identifier
        ProjectDirsName = $table.ProjectDirsName
        KeyringService = $table.KeyringService
        RemotePort = $table.RemotePort
        LogPrefix = $table.LogPrefix
        MprisBusSuffix = $table.MprisBusSuffix
        DataRoot = ConvertTo-OxiTideFullPath $dataRoot
        ConfigDir = ConvertTo-OxiTideFullPath $configDir
        CacheDir = ConvertTo-OxiTideFullPath $cacheDir
        LogsDir = ConvertTo-OxiTideFullPath $logsDir
        ExeName = $script:OxiTideExeName
        ProcessName = $script:OxiTideProcessName
    }
}

# The product name Tauri's Windows build puts in the exe's VERSIONINFO
# (tauri-build sets ProductName from the merged tauri.conf.json). Reading it
# never executes the file.
function Get-OxiTideExeProductName {
    [CmdletBinding()]
    param([Parameter(Mandatory = $true)][string]$Exe)
    $item = Get-Item -LiteralPath $Exe -ErrorAction Stop
    [string]$item.VersionInfo.ProductName
}

# Processes of this identity: same process name, same ProductName. A release
# process must never be killed (or counted) while a preview script runs.
function Get-OxiTideAppProcesses {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]$Identity,
        [scriptblock]$VersionInfoReader = { param($path) Get-OxiTideExeProductName -Exe $path }
    )
    Get-Process -Name $Identity.ProcessName -ErrorAction SilentlyContinue | Where-Object {
        $path = $null
        try { $path = $_.Path } catch { $path = $null }
        if (-not $path) { return $false }
        try {
            $product = [string](& $VersionInfoReader $path)
            return [string]::Equals($product, $Identity.ProductName, [StringComparison]::Ordinal)
        } catch {
            return $false
        }
    }
}

# The guard every script that reads or writes app state calls before it touches
# anything. It refuses unless `DataRoot` is exactly the chosen identity's data
# root and, when an executable is given, that executable's VERSIONINFO says it
# is a build of the same identity. The release identity additionally needs
# -ConfirmRelease: it is the owner's daily 1.x data.
#
# `VersionInfoReader` is a seam for the tests; production callers use the
# default reader, which never runs the exe.
function Assert-OxiTideTarget {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true)]$Identity,
        [Parameter(Mandatory = $true)][string]$DataRoot,
        [string]$Exe = "",
        [switch]$ConfirmRelease,
        [scriptblock]$VersionInfoReader = { param($path) Get-OxiTideExeProductName -Exe $path }
    )
    $root = ConvertTo-OxiTideFullPath $DataRoot
    $expected = ConvertTo-OxiTideFullPath $Identity.DataRoot
    $product = ""
    $exePath = ""

    Write-Host "OxiTide identity: $($Identity.Name) ($($Identity.ProductName))"
    Write-Host "  data root : $root"
    Write-Host "  config dir: $($Identity.ConfigDir)"
    Write-Host "  cache dir : $($Identity.CacheDir)"
    Write-Host "  logs dir  : $($Identity.LogsDir)"

    if (-not [string]::Equals($root, $expected, [StringComparison]::OrdinalIgnoreCase)) {
        throw "refusing to run: '$root' is not the $($Identity.Name) data root ('$expected')"
    }
    if (Test-Path -LiteralPath $root) {
        if (-not (Test-Path -LiteralPath $root -PathType Container)) {
            throw "refusing to run: '$root' exists and is not a directory"
        }
    }

    if ($Exe) {
        $exePath = ConvertTo-OxiTideFullPath $Exe
        if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
            throw "app binary not found: $exePath (build the $($Identity.Name) identity first)"
        }
        $product = [string](& $VersionInfoReader $exePath)
        $shown = if ($product) { $product } else { "<none>" }
        Write-Host "  executable: $exePath (ProductName: $shown)"
        if ([string]::IsNullOrWhiteSpace($product)) {
            throw "refusing to run: cannot read the product name from '$exePath'; a Tauri Windows build embeds the identity's product name in its version resource"
        }
        if (-not [string]::Equals($product, $Identity.ProductName, [StringComparison]::Ordinal)) {
            throw "refusing to run: '$exePath' is '$product', not '$($Identity.ProductName)'"
        }
    }

    if ($Identity.Name -eq "release" -and -not $ConfirmRelease) {
        throw "refusing to run: the release identity is the owner's daily 1.x data at '$root'. Check the paths above, then re-run with -ConfirmRelease."
    }

    [pscustomobject]@{
        Identity = $Identity
        DataRoot = $root
        Exe = $exePath
        ExeProductName = $product
    }
}
