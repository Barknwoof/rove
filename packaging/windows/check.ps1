# Installs Rove without questions, starts it, installs over it, and uninstalls it. Made for a throwaway Windows, such as
# a GitHub runner: it stops if Rove is already there.
# Usage: pwsh packaging/windows/check.ps1 <setup.exe> <folder for the screenshot>
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Shots)
$ErrorActionPreference = 'Stop'

$folder = "$env:LOCALAPPDATA\Programs\Rove"
$program = "$folder\rove.exe"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Rove.lnk"
if (Test-Path $folder) { throw "$folder exists already, so nothing was done" }
$data = Join-Path ([IO.Path]::GetTempPath()) "rove-check-$PID"

function Invoke-Setup([string]$Path) {
    $process = Start-Process $Path '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER' -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "$Path ended with $($process.ExitCode)" }
}

Invoke-Setup $Setup
foreach ($file in $program, $shortcut, "$folder\THIRD-PARTY-NOTICES.txt") {
    if (-not (Test-Path $file)) { throw "not installed: $file" }
}
"version shown by Windows: $((Get-Item $program).VersionInfo.ProductVersion)"
if (-not (Get-Item $program).VersionInfo.ProductVersion) { throw 'the program has no version' }

$env:ROVE_DATA_DIR = $data
$rove = Start-Process $program -PassThru
foreach ($second in 1..40) {
    Start-Sleep 1
    $rove.Refresh()
    if ($rove.HasExited) { throw "Rove ended by itself with $($rove.ExitCode)" }
    if ($rove.MainWindowHandle -ne 0 -and (Test-Path "$data\rove.db")) { break }
}
if ($rove.MainWindowHandle -eq 0) { throw 'no window after 40 seconds' }
if (-not (Test-Path "$data\rove.db")) { throw 'no library after 40 seconds' }
"window: $($rove.MainWindowTitle)"
Start-Sleep 3

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
try {
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save((Join-Path (Resolve-Path $Shots) "windows-$env:PROCESSOR_ARCHITECTURE.png"))
} catch { "no screenshot: $_" }

$rove.Refresh()
if ($rove.HasExited) { throw "Rove ended by itself with $($rove.ExitCode)" }
# An update while Rove runs.
Invoke-Setup $Setup
if (-not $rove.WaitForExit(10000)) { throw 'the update did not close the running Rove' }

Invoke-Setup "$folder\unins000.exe"
foreach ($second in 1..10) { if (Test-Path $program) { Start-Sleep 1 } }
foreach ($file in $program, $shortcut) {
    if (Test-Path $file) { throw "left behind: $file" }
}
if (-not (Test-Path "$data\rove.db")) { throw 'uninstalling took the library with it' }
"installed, started, updated and removed on $([Environment]::OSVersion.VersionString), $env:PROCESSOR_ARCHITECTURE"
