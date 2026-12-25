# Builds Bounds and packages it with Inno Setup.  Usage:  .\scripts\build_installer.ps1
#
# For another processor type, build the programs first and name their folder (with logo.ico in it):
#   .\scripts\build_installer.ps1 -Arch arm64 -Programs programs\arm64
param(
    [ValidateSet('x64', 'arm64', 'x86')][string]$Arch = 'x64',
    [string]$Programs = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if ($Programs) {
    $from = (Resolve-Path $Programs).Path
    $ico = Get-Item (Join-Path $from 'logo.ico')
} else {
    if ($Arch -ne 'x64') { throw 'Pass -Programs with the folder of the programs built for that processor type.' }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $from = Join-Path $root 'target\release'
    # The icon the installer shows: the build writes it next to the program.
    $ico = Get-ChildItem target\release\build -Recurse -Filter logo.ico | Sort-Object LastWriteTime -Descending | Select-Object -First 1
}

# A program that needs the Visual C++ runtime does not start on a PC without it.
foreach ($p in 'bounds.exe', 'bounds-settings.exe', 'bounds-recover.exe') {
    if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $from $p))) -match 'VCRUNTIME140') { throw "$p needs the Visual C++ runtime: build it with -Ctarget-feature=+crt-static (see .cargo\config.toml)" }
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$stage = Join-Path $root 'dist\stage'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $from 'bounds.exe'), (Join-Path $from 'bounds-settings.exe'), (Join-Path $from 'bounds-recover.exe'), LICENSE, THIRD-PARTY-NOTICES.md $stage
Copy-Item $ico.FullName (Join-Path $stage 'bounds.ico')

$iscc = @("$env:ProgramFiles\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 was not found. Install it from https://jrsoftware.org/isinfo.php' }
& $iscc "/DAppVersion=$version" "/DStageDir=$stage" "/DArch=$Arch" installer\bounds.iss
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
Write-Host "Installer written to dist\"
