# Assembles the website (site/ plus the pictures it shows) into dist\site, ready for GitHub Pages.
# Run from the repository root:  .\scripts\build_site.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$out = Join-Path $root 'dist\site'
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force (Join-Path $out 'assets\demos'), (Join-Path $out 'assets\images') | Out-Null
Copy-Item (Join-Path $root 'site\*') $out -Recurse -Force
Copy-Item (Join-Path $root 'site\.nojekyll') $out -Force -ErrorAction SilentlyContinue
Copy-Item (Join-Path $root 'assets\icons\Logo.svg') (Join-Path $out 'assets\logo.svg')
Copy-Item (Join-Path $root 'assets\fonts\Lexend-VariableFont_wght.ttf') (Join-Path $out 'assets\Lexend.ttf')
foreach ($g in 'welcome','rollup','tabs','portal','hide','colours','snap') {
    Copy-Item (Join-Path $root "assets\demos\$g.gif") (Join-Path $out 'assets\demos')
}
foreach ($p in 'themes.png') {
    Copy-Item (Join-Path $root "docs\images\$p") (Join-Path $out 'assets\images')
}
$og = Join-Path $root 'site\assets\og.png'
if (Test-Path $og) { Copy-Item $og (Join-Path $out 'assets\og.png') -Force }
Write-Host "Site built in $out"
