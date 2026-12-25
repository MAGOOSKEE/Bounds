# Starts the freshly built programs and checks that they stay open: used by the release workflow, on a machine of
# the processor type they were built for. Pictures of the screen go to the folder smoke\.
param([Parameter(Mandatory)][string]$Programs)
$ErrorActionPreference = 'Stop'
$from = (Resolve-Path $Programs).Path
$out = (New-Item -ItemType Directory -Force smoke).FullName
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
function Save-Screen([string]$name) {
    try {
        $b = [Windows.Forms.SystemInformation]::VirtualScreen
        $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
        $bmp.Save((Join-Path $out "$name.png"))
        $g.Dispose(); $bmp.Dispose()
    } catch { Write-Host "no picture of ${name}: $_" }
}

# This machine has the Microsoft C++ runtime, many PCs do not: the programs must not ask for its files.
foreach ($n in 'bounds.exe', 'bounds-settings.exe', 'bounds-recover.exe', 'bounds_menu.dll') {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $from $n)))
    if ($text -match '(?i)(vcruntime\d+\w*|msvcp\d+\w*|api-ms-win-crt-[\w-]+)\.dll') { throw "$n needs $($Matches[0]), which Windows does not come with" }
}

"Windows $([Environment]::OSVersion.Version), $env:PROCESSOR_ARCHITECTURE, Explorer running: $([bool](Get-Process explorer -ErrorAction SilentlyContinue))"

$settings = Start-Process (Join-Path $from 'bounds-settings.exe') -ArgumentList '--page', '2' -PassThru
Start-Sleep 8
$settings.Refresh()
if ($settings.HasExited) { throw "bounds-settings.exe closed by itself (code $($settings.ExitCode))" }
"bounds-settings.exe: open, window '$($settings.MainWindowTitle)', $([math]::Round($settings.PrivateMemorySize64 / 1MB)) MB"
Save-Screen 'settings'
Stop-Process -Id $settings.Id -Force

# Something for Bounds to arrange.
$desk = [Environment]::GetFolderPath('Desktop')
foreach ($n in 'Notes.txt', 'Plan.txt', 'Budget.csv') { Set-Content (Join-Path $desk $n) 'test' }
Start-Sleep 2
$app = Start-Process (Join-Path $from 'bounds.exe') -PassThru
Start-Sleep 10
$app.Refresh()
if ($app.HasExited) { throw "bounds.exe closed by itself (code $($app.ExitCode))" }
"bounds.exe: running, $([math]::Round($app.PrivateMemorySize64 / 1MB)) MB"
Save-Screen 'desktop'
& (Join-Path $from 'bounds.exe') --diagnose
Start-Sleep 3
Get-ChildItem "$env:APPDATA\Bounds" -File -ErrorAction SilentlyContinue | Where-Object { $_.Length -lt 1MB } | Copy-Item -Destination $out
& (Join-Path $from 'bounds.exe') --quit
if (-not $app.WaitForExit(15000)) { Stop-Process -Id $app.Id -Force; throw 'bounds.exe did not close when asked to' }
if (Test-Path "$env:APPDATA\Bounds\crash.txt") { throw (Get-Content "$env:APPDATA\Bounds\crash.txt" -Raw) }
'All programs started and closed as they should.'
