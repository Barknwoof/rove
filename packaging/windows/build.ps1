# Builds rove.exe and its installer into target\packages. Not signed. Needs Visual Studio's C++ tools with a Windows
# SDK, CMake, Inno Setup 6, Git Bash and the notices from packaging/notices/generate.sh.
# Usage: pwsh packaging/windows/build.ps1
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Set-Location (Join-Path $PSScriptRoot '..\..')
if (-not (Test-Path target\notices\THIRD-PARTY-NOTICES.txt)) { throw 'run packaging/notices/generate.sh first' }

$number = @{}
foreach ($line in (& 'C:\Program Files\Git\bin\bash.exe' packaging/version.sh)) {
    $name, $value = $line -split '=', 2
    $number[$name] = $value
}
$version = $number.ROVE_VERSION
$build = $number.ROVE_BUILD
$major, $minor, $patch = $version -split '\.'

$work = 'target\windows-package'
$out = Join-Path (Get-Location) 'target\packages'
if (Test-Path $work) { Remove-Item -Recurse $work }
New-Item -ItemType Directory -Force $work, $out | Out-Null

$kits = "${env:ProgramFiles(x86)}\Windows Kits\10"
$rc = Get-ChildItem "$kits\bin\10.*\x64\rc.exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $rc) { throw 'no resource compiler found: install a Windows SDK' }
$include = "$kits\Include\$($rc.Directory.Parent.Name)"
$resource = Join-Path (Get-Location) "$work\rove.res"
& $rc.FullName /nologo /I "$include\um" /I "$include\shared" /d MAJOR=$major /d MINOR=$minor /d PATCH=$patch `
    /d BUILD=$build /fo $resource packaging\windows\rove.rc

# With the C runtime inside the program, a fresh Windows needs no Visual C++ package. Naming the target keeps the flag
# away from build scripts.
$target = 'x86_64-pc-windows-msvc'
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo rustc --release --locked -p rove-desktop --bin rove-desktop --target $target -- -C "link-arg=$resource"
Copy-Item "target\$target\release\rove-desktop.exe" "$work\rove.exe"

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
& $iscc /Qp "/DVersion=$version" "/DBuild=$build" "/DOutputDir=$out" packaging\windows\rove.iss
Get-ChildItem $out
