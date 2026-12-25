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
foreach ($g in 'welcome','create','gather','fill','resize','snap','rollup','dock','dropdown','tabs','tab-styles','titlebar','portal','sort','layouts','hide','fit','colours','widgets') {
    Copy-Item (Join-Path $root "assets\demos\$g.gif") (Join-Path $out 'assets\demos')
}
foreach ($p in 'themes-day.webp','restore-dialog.png') {
    Copy-Item (Join-Path $root "docs\images\$p") (Join-Path $out 'assets\images')
}
$og = Join-Path $root 'site\assets\og.png'
if (Test-Path $og) { Copy-Item $og (Join-Path $out 'assets\og.png') -Force }

# The wiki: each page in site\wiki holds only its own text. _template.html goes round it, and the menu and the
# previous and next links come from _nav.txt (a line is "# Group" or "file.html | Title").
$wiki = Join-Path $out 'wiki'
$template = Get-Content (Join-Path $wiki '_template.html') -Raw -Encoding UTF8
$nav = Get-Content (Join-Path $wiki '_nav.txt') -Encoding UTF8 | Where-Object { $_.Trim() }
$pages = @($nav | Where-Object { $_ -notmatch '^#' } | ForEach-Object { $f, $t = $_ -split '\|', 2; [pscustomobject]@{ File = $f.Trim(); Name = $t.Trim() } })
$utf8 = New-Object System.Text.UTF8Encoding $false
$link = { param($f) if ($f -eq 'index.html') { './' } else { $f } }
for ($i = 0; $i -lt $pages.Count; $i++) {
    $page = $pages[$i]
    $path = Join-Path $wiki $page.File
    $text = Get-Content $path -Raw -Encoding UTF8
    if ($text -notmatch '<!-- title: (.+?) -->') { throw "$($page.File) has no title line" }
    $title = $Matches[1]
    if ($text -notmatch '<!-- description: (.+?) -->') { throw "$($page.File) has no description line" }
    $description = $Matches[1]
    $body = ($text -replace '(?m)^<!-- (title|description): .+? -->\r?\n', '').Trim()
    $menu = foreach ($line in $nav) {
        if ($line -match '^#\s*(.+)$') { "<h2>$($Matches[1])</h2>"; continue }
        $f, $t = $line -split '\|', 2 | ForEach-Object { $_.Trim() }
        $here = if ($f -eq $page.File) { ' aria-current="page"' } else { '' }
        "<a href=""$(& $link $f)""$here>$t</a>"
    }
    $pager = @()
    if ($i -gt 0) { $pager += "<a rel=""prev"" href=""$(& $link $pages[$i - 1].File)""><span>Back</span>$($pages[$i - 1].Name)</a>" }
    if ($i -lt $pages.Count - 1) { $pager += "<a rel=""next"" href=""$(& $link $pages[$i + 1].File)""><span>Next</span>$($pages[$i + 1].Name)</a>" }
    $html = $template
    foreach ($part in @(@('title', $title), @('description', $description), @('canonical', $(if ($page.File -eq 'index.html') { '' } else { $page.File })), @('file', $page.File), @('nav', ($menu -join "`n")), @('pager', ($pager -join '')), @('body', $body))) {
        $html = $html.Replace("{{$($part[0])}}", $part[1])
    }
    $html = $html.Replace('Bounds wiki: Bounds wiki', 'Bounds wiki')
    [IO.File]::WriteAllText($path, $html, $utf8)
}
Remove-Item (Join-Path $wiki '_template.html'), (Join-Path $wiki '_nav.txt')
# Nothing may be left out: a page that is not in the menu, or a link to a page or picture that does not exist.
$bad = @(Get-ChildItem $wiki -Filter *.html | Where-Object { $_.Name -notin $pages.File } | ForEach-Object { "$($_.Name) is not in _nav.txt" })
foreach ($f in Get-ChildItem $out -Recurse -Filter *.html | Where-Object { $_.Name -ne '404.html' }) {
    foreach ($m in [regex]::Matches([IO.File]::ReadAllText($f.FullName), '(?:href|src)="(?!https?:|#)([^"#]+)(?:#[^"]*)?"')) {
        if (-not (Test-Path (Join-Path $f.DirectoryName $m.Groups[1].Value))) { $bad += "$($f.Name): $($m.Groups[1].Value) does not exist" }
    }
}
if ($bad) { throw ($bad -join "`n") }
Write-Host "Site built in $out"
