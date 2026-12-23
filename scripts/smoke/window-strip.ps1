# What the window's material looks like on screen, as numbers (Glass, plan
# 2026-12-23-v2.1-glass.md, step 10).
#
#   powershell -ExecutionPolicy Bypass -File scripts/smoke/window-strip.ps1 -Seconds 20
#
# Reads an empty strip of OxiTide's window from the screen and prints the mean
# and the spread (standard deviation) of its brightness, 0 to 255, about twice a
# second. It keeps no picture. The strip must be visible and empty: by default
# it lies in the title band, which only the page's ground shows through.
#
#   spread 0        a flat fill: no material, or Windows' flat colour for a
#                   window without the focus (dark Acrylic 84, light 211)
#   spread above 1  Acrylic showing what is behind the window (over a plain
#                   background it is flat as well: put something behind it)
#
# Mica takes one soft tone from the wallpaper, so its spread is near 0 too.
param(
  [int]$Seconds = 10,
  # The strip, in percent of the window's width and in pixels from its top.
  [int]$LeftPercent = 45,
  [int]$WidthPercent = 25,
  [int]$Top = 6,
  [int]$Height = 16,
  [ValidateSet("preview", "release")] [string]$Identity = "preview",
  [switch]$ConfirmRelease
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\lib\identity.ps1")
$identityInfo = Get-OxiTideIdentity -Identity $Identity
Assert-OxiTideTarget -Identity $identityInfo -DataRoot $identityInfo.DataRoot -ConfirmRelease:$ConfirmRelease | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace OxiStrip -Name Win -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@
[OxiStrip.Win]::SetProcessDPIAware() | Out-Null

$app = Get-OxiTideAppProcesses -Identity $identityInfo | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { Write-Host "$($identityInfo.ProductName) has no window open"; exit 1 }
$window = $app.MainWindowHandle

$end = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $end) {
  $rect = New-Object OxiStrip.Win+RECT
  if ([OxiStrip.Win]::IsIconic($window) -or -not [OxiStrip.Win]::GetWindowRect($window, [ref]$rect)) {
    Write-Host "minimized or gone"
  } else {
    $wide = $rect.Right - $rect.Left
    $size = New-Object System.Drawing.Size ([int]($wide * $WidthPercent / 100)), $Height
    $bitmap = New-Object System.Drawing.Bitmap $size.Width, $size.Height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
      $graphics.CopyFromScreen(($rect.Left + [int]($wide * $LeftPercent / 100)), ($rect.Top + $Top), 0, 0, $size)
      $sum = 0.0; $squares = 0.0; $count = 0
      for ($y = 0; $y -lt $size.Height; $y += 3) {
        for ($x = 0; $x -lt $size.Width; $x += 3) {
          $c = $bitmap.GetPixel($x, $y)
          $l = 0.2126 * $c.R + 0.7152 * $c.G + 0.0722 * $c.B
          $sum += $l; $squares += $l * $l; $count++
        }
      }
      $mean = $sum / $count
      $spread = [Math]::Sqrt([Math]::Max(0, $squares / $count - $mean * $mean))
      $focus = if ([OxiStrip.Win]::GetForegroundWindow() -eq $window) { "focused" } else { "not focused" }
      Write-Host ("{0:HH:mm:ss}  mean {1,5:N1}  spread {2,4:N1}  {3}" -f (Get-Date), $mean, $spread, $focus)
    } finally {
      $graphics.Dispose()
      $bitmap.Dispose()
    }
  }
  Start-Sleep -Milliseconds 400
}
