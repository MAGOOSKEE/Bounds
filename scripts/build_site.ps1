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
foreach ($g in 'welcome','create','gather','fill','resize','snap','rollup','dock','dropdown','tabs','tab-styles','titlebar','portal','order', 'search', 'names', 'several', 'opening','sort','layouts','hide','fit','colours','widgets', 'playing', 'playing-plus', 'photos') {
    Copy-Item (Join-Path $root "assets\demos\$g.gif") (Join-Path $out 'assets\demos')
}
foreach ($p in 'themes-day.webp','restore-dialog.png') {
    Copy-Item (Join-Path $root "docs\images\$p") (Join-Path $out 'assets\images')
}
$og = Join-Path $root 'site\assets\og.png'
if (Test-Path $og) { Copy-Item $og (Join-Path $out 'assets\og.png') -Force }

# Widgets with pictures: each folder in site\packages becomes one file. (An ordinary zip, and always the same one, so that
# Bounds knows it again: no dates in it, and the script first.)
Add-Type -AssemblyName System.IO.Compression
$packed = @{}
foreach ($d in Get-ChildItem (Join-Path $out 'packages') -Directory) {
    $zip = New-Object IO.Compression.ZipArchive ([IO.File]::Create((Join-Path $out "wiki\files\widgets\$($d.Name).bwidget"))), ([IO.Compression.ZipArchiveMode]::Create)
    foreach ($f in Get-ChildItem $d.FullName -File | Sort-Object @{ e = { $_.Name -ne 'widget.lua' } }, Name) {
        $entry = $zip.CreateEntry($f.Name)
        $entry.LastWriteTime = [DateTimeOffset]'2026-01-01'
        $to = $entry.Open()
        $bytes = [IO.File]::ReadAllBytes($f.FullName)
        $to.Write($bytes, 0, $bytes.Length)
        $to.Dispose()
    }
    $zip.Dispose()
    $packed[$d.Name] = [IO.File]::ReadAllText((Join-Path $d.FullName 'widget.lua'))
}
Remove-Item (Join-Path $out 'packages') -Recurse -Force

# The store. Its list (store.txt, which the program shows: see src\store.rs) and its page are made from the widgets and
# themes themselves, so a new one needs only its own file and a picture (590 x 440) in site\store.
$utf8 = New-Object System.Text.UTF8Encoding $false
$inFull = @{ internet = 'use the internet ({0})'; open = 'open {0}'; read = 'read {0}'; write = 'change {0}'; run = 'run {0}'; playing = 'see and control what is playing' }
$items = foreach ($f in Get-ChildItem (Join-Path $out 'wiki\files\widgets\*.lua'), (Join-Path $out 'wiki\files\widgets\*.bwidget'), (Join-Path $out 'themes\*.btheme')) {
    $package = $f.Extension -eq '.bwidget'
    $text = if ($package) { $packed[$f.BaseName] } else { [IO.File]::ReadAllText($f.FullName) }
    $widget = $package -or $f.Extension -eq '.lua'
    $line = { param($key) if ($text -match "(?m)^$key\s*(.+?)\s*$") { $Matches[1] } }
    $kind = if ($widget) { 'widgets' } else { 'themes' }
    $asks = foreach ($m in [regex]::Matches($text, '(?m)^-- needs:[ \t]*(\w+)[ \t]*(\S*)')) {
        $what = $inFull[$m.Groups[1].Value]
        if (-not $what) { throw "$($f.Name) needs something this script has no words for: $($m.Value)" }
        $what -f ($m.Groups[2].Value -replace '^https://')
    }
    # (What Bounds 0.5.0 cannot use goes into the list under a word it does not know, so that it leaves the line out.)
    $new = $package -or ($widget -and $text -match '(?m)^-- needs:[ \t]*playing')
    $item = [pscustomobject]@{
        Kind = $kind; New = $new; Id = $f.BaseName; File = $(if ($widget) { "wiki/files/widgets/$($f.Name)" } else { "themes/$($f.Name)" })
        Title = & $line $(if ($widget) { '-- name:' } else { 'name=' })
        By = & $line $(if ($widget) { '-- by:' } else { 'author=' })
        About = & $line $(if ($widget) { '-- about:' } else { 'description=' })
        Asks = $(if ($widget) { (@($asks) -join ', ') -replace ', ([^,]+)$', ' and $1' })
        Picture = "store/$kind/$($f.BaseName).jpg"; Hash = ''
    }
    foreach ($p in 'Title', 'By', 'About') { if (-not $item.$p -or $item.$p.Contains("`t")) { throw "The store cannot show $($f.Name): $p is missing" } }
    if ($f.BaseName -cnotmatch '^[a-z0-9][a-z0-9-]{0,39}$') { throw "$($f.Name): a link cannot say this name (see src\link.rs)" }
    $picture = Join-Path $out $item.Picture
    if (-not (Test-Path $picture)) { throw "The store has no picture of $($f.Name): $($item.Picture)" }
    $item.Hash = (Get-FileHash $picture -Algorithm SHA256).Hash.Substring(0, 12).ToLower()
    $item
}
$items = @($items | Sort-Object @{ e = 'Kind'; Descending = $true }, Title)
$list = @('# The store of Bounds. Made by scripts\build_site.ps1.') + @($items | ForEach-Object { $(if ($_.New) { 'packages' } else { $_.Kind }), $_.Id, $_.Hash, $_.Title, $_.By, $_.About, $_.Asks -join "`t" })
[IO.File]::WriteAllText((Join-Path $out 'store.txt'), ($list -join "`n") + "`n", $utf8)
$shop = [IO.File]::ReadAllText((Join-Path $out 'store.html'))
foreach ($kind in 'widgets', 'themes') {
    $cards = foreach ($i in $items | Where-Object Kind -eq $kind) {
        $t, $by, $about, $asks = $i.Title, $i.By, $i.About, $i.Asks | ForEach-Object { [Net.WebUtility]::HtmlEncode([string]$_) }
        $one = if ($kind -eq 'widgets') { 'widget' } else { 'theme' }
        "<li>`n<img src=""$($i.Picture)"" alt=""The $one $t."" width=""590"" height=""440"" loading=""lazy"">`n<h3>$t</h3>`n<p class=""by"">by $by</p>`n<p>$about</p>"
        if ($asks) { "<p class=""asks"">Asks to $asks.</p>" }
        if ($i.New) { '<p class="asks">Needs Bounds 0.5.1 or newer.</p>' }
        "<p class=""get""><a class=""btn"" href=""bounds://$kind/$($i.Id)"" aria-label=""Add $t to Bounds"">Add to Bounds</a> <a href=""$($i.File)"" aria-label=""Download $t"" download>Download</a></p>`n</li>"
    }
    $shop = $shop.Replace("{{$kind}}", ($cards -join "`n"))
}
[IO.File]::WriteAllText((Join-Path $out 'store.html'), $shop, $utf8)

# The wiki: each page in site\wiki holds only its own text. _template.html goes round it, and the menu and the
# previous and next links come from _nav.txt (a line is "# Group" or "file.html | Title"; "- file.html | Title" is a page that old links lead to,
# which is left out of the menu).
$wiki = Join-Path $out 'wiki'
$template = Get-Content (Join-Path $wiki '_template.html') -Raw -Encoding UTF8
$nav = Get-Content (Join-Path $wiki '_nav.txt') -Encoding UTF8 | Where-Object { $_.Trim() }
$old = @($nav | Where-Object { $_ -match '^-' }).Count
$pages = @(@($nav -notmatch '^[#-]') + @($nav -match '^-') | ForEach-Object { $f, $t = ($_ -replace '^-') -split '\|', 2; [pscustomobject]@{ File = $f.Trim(); Name = $t.Trim() } })
$nav = @($nav | Where-Object { $_ -notmatch '^-' })
$find = New-Object System.Collections.ArrayList
$plain = { param($t) ([Net.WebUtility]::HtmlDecode(($t -replace '<svg[\s\S]*?</svg>|<[^>]+>', ' ')) -replace '\s+', ' ').Trim() }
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
    if ($body.Contains('{{icons}}')) {
        # Every icon a widget can draw, with its name.
        $icons = Get-ChildItem (Join-Path $root 'assets\icons\widgets\*.svg') | Sort-Object Name | ForEach-Object {
            '<li>' + [IO.File]::ReadAllText($_.FullName).Trim().Replace('#000', 'currentColor').Replace('#f00', 'var(--accent)').Replace('<svg ', '<svg aria-hidden="true" ') + "<code>$($_.BaseName)</code></li>"
        }
        $body = $body.Replace('{{icons}}', "<ul class=""icons"">`n" + ($icons -join "`n") + "`n</ul>")
    }
    # Every heading gets a name to link to, and its text goes into the list for "Find in the wiki" (find.js).
    $body = [regex]::Replace($body, '<(h[23])>(.+?)</\1>', { param($m) $id = ((& $plain $m.Groups[2].Value).ToLower() -replace '[^a-z0-9]+', '-').Trim('-'); "<$($m.Groups[1].Value) id=""$id"">$($m.Groups[2].Value)</$($m.Groups[1].Value)>" })
    if ($page.File -ne 'index.html' -and $i -lt $pages.Count - $old) {
        $parts = [regex]::Split($body, '(?=<h[23] id=")')
        [void]$find.Add(@($page.File, $title, '', $title, (& $plain $parts[0])))
        foreach ($p in $parts | Select-Object -Skip 1) {
            if ($p -match '^<h[23] id="([^"]+)">(.+?)</h[23]>([\s\S]*)$') { $id, $head, $rest = $Matches[1], $Matches[2], $Matches[3]; [void]$find.Add(@($page.File, $title, $id, (& $plain $head), (& $plain $rest))) }
        }
    }
    $menu = foreach ($line in $nav) {
        if ($line -match '^#\s*(.+)$') { "<h2>$($Matches[1])</h2>"; continue }
        $f, $t = $line -split '\|', 2 | ForEach-Object { $_.Trim() }
        $here = if ($f -eq $page.File) { ' aria-current="page"' } else { '' }
        "<a href=""$(& $link $f)""$here>$t</a>"
    }
    $pager = @()
    if ($i -gt 0 -and $i -lt $pages.Count - $old) { $pager += "<a rel=""prev"" href=""$(& $link $pages[$i - 1].File)""><span>Back</span>$($pages[$i - 1].Name)</a>" }
    if ($i -lt $pages.Count - $old - 1) { $pager += "<a rel=""next"" href=""$(& $link $pages[$i + 1].File)""><span>Next</span>$($pages[$i + 1].Name)</a>" }
    $html = $template
    foreach ($part in @(@('title', $title), @('description', $description), @('canonical', $(if ($page.File -eq 'index.html') { '' } else { $page.File })), @('file', $page.File), @('nav', ($menu -join "`n")), @('pager', ($pager -join '')), @('body', $body))) {
        $html = $html.Replace("{{$($part[0])}}", $part[1])
    }
    $html = $html.Replace('Bounds wiki: Bounds wiki', 'Bounds wiki')
    [IO.File]::WriteAllText($path, $html, $utf8)
}
[IO.File]::WriteAllText((Join-Path $wiki 'find.json'), (ConvertTo-Json @($find) -Compress -Depth 4), $utf8)
Remove-Item (Join-Path $wiki '_template.html'), (Join-Path $wiki '_nav.txt')
# Nothing may be left out: a page that is not in the menu, or a link to a page or picture that does not exist.
$bad = @(Get-ChildItem $wiki -Filter *.html | Where-Object { $_.Name -notin $pages.File } | ForEach-Object { "$($_.Name) is not in _nav.txt" })
foreach ($f in Get-ChildItem $out -Recurse -Filter *.html | Where-Object { $_.Name -ne '404.html' }) {
    # (An "Add to Bounds" link names a file of this website: see src\link.rs.)
    foreach ($m in [regex]::Matches([IO.File]::ReadAllText($f.FullName), 'href="(bounds:[^"]*)"')) {
        $file = $m.Groups[1].Value -creplace '^bounds://widgets/([a-z0-9-]+)$', 'wiki\files\widgets\$1.lua' -creplace '^bounds://themes/([a-z0-9-]+)$', 'themes\$1.btheme'
        if ($file -like 'bounds:*' -or -not ((Test-Path (Join-Path $out $file)) -or (Test-Path (Join-Path $out ($file -replace '\.lua$', '.bwidget'))))) { $bad += "$($f.Name): $($m.Groups[1].Value) adds nothing" }
    }
    foreach ($m in [regex]::Matches([IO.File]::ReadAllText($f.FullName), '(?:href|src)="(?!https?:|bounds:|#)([^"#]+)(?:#[^"]*)?"')) {
        if (-not (Test-Path (Join-Path $f.DirectoryName $m.Groups[1].Value))) { $bad += "$($f.Name): $($m.Groups[1].Value) does not exist" }
    }
}
if ($bad) { throw ($bad -join "`n") }
Write-Host "Site built in $out"
