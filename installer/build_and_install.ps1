# Builds BuzzAnimate, rebuilds its installer and installs it, in one go (user 2026-12-18: "with
# every build the installer is updated and the app is installed"):
#   powershell -ExecutionPolicy Bypass -File installer\build_and_install.ps1
#
# The app is installed in place (see setup_env.ps1), so "installing" is the shortcuts, the entry in
# Settings > Apps and installer\installed.json. Searching BuzzAnimate in the Start menu runs
# BuzzAnimate.vbs, which starts target\release\buzzanimate.exe: the build made here.
#
# -Refresh: the build has just been made (BuzzAnimate.bat calls it that way); only the installer
# and the install are brought up to date.
param([switch]$Refresh)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target\release\buzzanimate.exe"

if (-not $Refresh) {
    # Windows will not let a running program be replaced.
    if (Get-Process buzzanimate -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        Write-Host "BuzzAnimate is open. Save your work, close it and run this again."
        exit 1
    }
    Push-Location $root
    # cargo reports on stderr, which PowerShell 5.1 would take for a failure under "Stop".
    $ErrorActionPreference = "Continue"
    & cargo build --release -p buzz-app
    $code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    Pop-Location
    if ($code -ne 0) { Write-Host "The build failed. The installed version is left as it was."; exit $code }
}

& (Join-Path $PSScriptRoot "build_installer.ps1")

# Setup checks the build again (nothing left to do), then writes the shortcuts, the Apps entry and
# the marker. Hidden: there is nothing to answer, and its log is logs\setup.log.
$setup = Join-Path $PSScriptRoot "BuzzAnimate Setup.exe"
$p = Start-Process -FilePath $setup -ArgumentList "--quiet" -WindowStyle Hidden -PassThru -Wait
if ($p.ExitCode -ne 0) { Write-Host "Setup failed (exit code $($p.ExitCode)). See logs\setup.log"; exit 1 }
Write-Host ("BuzzAnimate is installed: the build of {0:yyyy-MM-dd HH:mm}" -f (Get-Item $exe).LastWriteTime)
exit 0
