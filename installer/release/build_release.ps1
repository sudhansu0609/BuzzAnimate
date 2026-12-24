# Makes the installer to give to other people: installer\release\BuzzAnimate-Setup-<version>.exe
#   powershell -ExecutionPolicy Bypass -File installer\release\build_release.ps1
# It holds the built app and needs nothing on the other PC. (installer\build_and_install.ps1 is
# the other one: it installs in place, on the machine BuzzAnimate is written on.)
# -NoBuild packs target\release\buzzanimate.exe as it is.
param([switch]$NoBuild)
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
if (-not $NoBuild) {
    Push-Location $root; $ErrorActionPreference = "Continue"
    & cargo build --release -p buzz-app; $code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"; Pop-Location
    if ($code -ne 0) { throw "The build failed; no installer was made." }
}
$exe = Join-Path $root "target\release\buzzanimate.exe"
$version = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

$stage = Join-Path $env:TEMP ("buzzanimate_release_" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    Copy-Item $exe $stage
    # What the app is linked to that a fresh Windows does not have.
    Copy-Item (Join-Path $root "target\release\DirectML.dll") $stage
    $crt = Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\*CRT*", "$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\*CRT*" -Directory -ErrorAction SilentlyContinue | Sort-Object FullName | Select-Object -Last 1
    if (-not $crt) { throw "The Visual C++ runtime files were not found (Visual Studio Build Tools, VC\Redist)." }
    foreach ($dll in "msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll") { Copy-Item (Join-Path $crt.FullName $dll) $stage }
    Copy-Item (Join-Path $root "docs\USER_GUIDE.md") (Join-Path $stage "USER_GUIDE.md")

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = Join-Path $env:TEMP ("app_" + [guid]::NewGuid().ToString("N") + ".zip")
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip, [IO.Compression.CompressionLevel]::Optimal, $false)
    $csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    $out = Join-Path $here ("BuzzAnimate-Setup-{0}.exe" -f $version)
    & $csc /nologo /target:winexe /optimize+ /r:System.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll "/win32icon:$(Join-Path $root 'assets\buzzanimate.ico')" "/resource:$zip,app.zip" "/out:$out" (Join-Path $here "Setup.cs")
    if ($LASTEXITCODE -ne 0) { throw "compiling the installer failed" }
    Write-Host ("{0}  {1:N1} MB" -f $out, ((Get-Item $out).Length / 1MB))
}
finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    if ($zip) { Remove-Item $zip -ErrorAction SilentlyContinue }
}
