# Builds Bounds and packages it as an MSIX for the Microsoft Store.
#
#   .\scripts\build_msix.ps1 -IdentityName <Package/Identity/Name> -Publisher <Package/Identity/Publisher> -PublisherDisplayName <Package/Properties/PublisherDisplayName>
#
# Take the three values from Partner Center (Product management > Product identity). The Store signs the
# package itself, so the file written to dist\ is uploaded as it is.
#
# For another processor type, build the programs first, then add -Arch arm64 (or x86) and -Programs <their folder>.
#
# For a trial run on a PC, add -TestSign: it makes a throwaway certificate, signs the package with it and writes its
# public part to dist\BoundsTest.cer. Trust that file (Local Machine > Trusted People) and double-click the .msix.
param(
    [string]$IdentityName = 'MAGOOSKEE.Bounds',
    [string]$Publisher = '',
    [string]$PublisherDisplayName = 'MAGOOSKEE',
    [ValidateSet('x64', 'arm64', 'x86')][string]$Arch = 'x64',
    [string]$Programs = '',
    [switch]$TestSign,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Publisher) {
    if ($TestSign) { $Publisher = 'CN=BoundsTest' }
    else { throw 'Pass -Publisher with the value from Partner Center (it looks like CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX).' }
}

if ($Arch -ne 'x64' -and -not $Programs) { throw 'Pass -Programs with the folder of the programs built for that processor type.' }
if (-not $SkipBuild -and -not $Programs) {
    # Keep this PC's folder names, and so the user name in them, out of the programs. These flags replace the ones
    # in .cargo\config.toml, so the C++ runtime is built in here too.
    $before = $env:CARGO_ENCODED_RUSTFLAGS
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~" + [char]31 + "--remap-path-prefix=$root=." + [char]31 + '-Ctarget-feature=+crt-static'
    # (--workspace: with the library for the desktop menu, which only the package has.)
    try { cargo build --release --workspace } finally { $env:CARGO_ENCODED_RUSTFLAGS = $before }
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
# The Store refuses a package whose first number is 0 and keeps the last number for itself, so the
# package counts one higher in the first place (app 0.3.1 is package 1.3.1.0, app 1.0.0 will be 2.0.0.0).
$v = $version.Split('.')
$pkgVersion = "{0}.{1}.{2}.0" -f ([int]$v[0] + 1), $v[1], $v[2]
$stage = Join-Path $root 'dist\msix-stage'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
$from = if ($Programs) { (Resolve-Path $Programs).Path } else { Join-Path $root 'target\release' }
Copy-Item (Join-Path $from 'bounds.exe'), (Join-Path $from 'bounds-settings.exe'), (Join-Path $from 'bounds-recover.exe'), (Join-Path $from 'bounds_menu.dll'), LICENSE, THIRD-PARTY-NOTICES.md $stage
Copy-Item msix\Assets (Join-Path $stage 'Assets') -Recurse

# Refuse to package a program that still names the folder of the person building it.
foreach ($exe in Get-ChildItem $stage\* -Include *.exe, *.dll) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe.FullName))
    if ($text.IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        throw "$($exe.Name) contains $env:USERPROFILE. Build it again without -SkipBuild."
    }
    # (And one that needs the Visual C++ runtime: it does not start on a PC without it.)
    if ($text.Contains('VCRUNTIME140')) { throw "$($exe.Name) needs the Visual C++ runtime. Build it again without -SkipBuild." }
}

$manifest = Get-Content msix\AppxManifest.xml.in -Raw
$manifest = $manifest.Replace('@IDENTITY_NAME@', $IdentityName).Replace('@PUBLISHER@', $Publisher).Replace('@PUBLISHER_DISPLAY_NAME@', $PublisherDisplayName).Replace('@VERSION@', $pkgVersion).Replace('@ARCH@', $Arch)
[IO.File]::WriteAllText((Join-Path $stage 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding($false)))

# The Windows SDK tools.
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '^10\.' -and (Test-Path (Join-Path $_.FullName 'x64\makeappx.exe')) } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $kit) { throw 'The Windows SDK (makeappx.exe) was not found. Install the Windows 10/11 SDK.' }
$bin = Join-Path $kit.FullName 'x64'

# Index the logos so Windows picks the right size for the screen's scaling.
$cfg = Join-Path $root 'dist\priconfig.xml'
& "$bin\makepri.exe" createconfig /cf $cfg /dq en-US /pv 10.0.0 /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'makepri createconfig failed' }
# One package, so one resource index: without this the larger logos go into separate indexes that only a
# bundle would load.
$xml = (Get-Content $cfg -Raw) -replace '(?s)<packaging>.*?</packaging>', ''
Set-Content $cfg $xml -Encoding utf8
& "$bin\makepri.exe" new /pr $stage /cf $cfg /mn (Join-Path $stage 'AppxManifest.xml') /of (Join-Path $stage 'resources.pri') /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'makepri new failed' }

$out = Join-Path $root "dist\Bounds-$version-$Arch.msix"
Remove-Item $out -ErrorAction SilentlyContinue
& "$bin\makeappx.exe" pack /d $stage /p $out /o
if ($LASTEXITCODE -ne 0) { throw 'makeappx failed' }

if ($TestSign) {
    # One throwaway certificate is kept in your certificate store and reused, so a PC only has to trust it once.
    $cert = Get-ChildItem 'Cert:\CurrentUser\My' | Where-Object { $_.Subject -eq $Publisher -and $_.FriendlyName -eq 'Bounds test package' } | Select-Object -First 1
    if (-not $cert) {
        $cert = New-SelfSignedCertificate -Type Custom -Subject $Publisher -KeyUsage DigitalSignature -FriendlyName 'Bounds test package' `
            -CertStoreLocation 'Cert:\CurrentUser\My' -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
    }
    & "$bin\signtool.exe" sign /fd SHA256 /sha1 $cert.Thumbprint $out
    if ($LASTEXITCODE -ne 0) { throw 'signtool failed' }
    Export-Certificate -Cert $cert -FilePath (Join-Path $root 'dist\BoundsTest.cer') | Out-Null
    Write-Host 'Test certificate written to dist\BoundsTest.cer'
}
Write-Host "Package written to $out"
