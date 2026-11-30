# Perf scenario S18 needs an exe built with oxitide-app's `perf-cast` feature
# (`npm --prefix ui run app:build:perf-cast`): its fake TIDAL Connect device
# and cloud queue exist in no other build. Dot-source this file and call
# Test-PerfCastExe to tell such an exe apart without running it: the feature
# compiles in a marker string (`BUILD_MARKER` in
# crates/oxitide-app/src/perf_cast/fake.rs) that a plain build never contains.

$script:PerfCastMarker = "oxitide-perf-cast-fake-device-v1"
$script:PerfCastBuildHint = "npm --prefix ui run app:build:perf-cast"

function Test-PerfCastExe([Parameter(Mandatory = $true)][string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $false }
    # ISO-8859-1 maps every byte to one char, so the ASCII marker reads as is.
    $text = [IO.File]::ReadAllText($Path, [Text.Encoding]::GetEncoding(28591))
    return $text.Contains($script:PerfCastMarker)
}
