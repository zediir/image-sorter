<#
Installs Image Sorter for the current user, or updates it: run this again after changing the code.
Votes and settings are in %APPDATA%\Image Sorter and are never touched.

    .\install.ps1              build, then install or update
    .\install.ps1 -Uninstall   remove the program, keep votes and settings
#>
param([switch] $Uninstall)

$ErrorActionPreference = 'Stop'

$directory = Join-Path $env:LOCALAPPDATA 'Programs\Image Sorter'
$program = Join-Path $directory 'Image Sorter.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Image Sorter.lnk'

if (-not $Uninstall) {
    Push-Location $PSScriptRoot
    try { cargo build --release } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'The build failed, so nothing was changed.' }
}

# Windows can't replace a program while it's running.
$running = @(Get-Process -Name 'Image Sorter' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $program })
# A slideshow has no window to close. It carries on where it was when it's started again.
$slideshows = @($running | Where-Object {
    (Get-CimInstance Win32_Process -Filter "ProcessId = $($_.Id)").CommandLine -like '*--slideshow*'
})
$running = @($running | Where-Object { $_.Id -notin $slideshows.Id })
foreach ($process in $slideshows) {
    $process.Kill()
    $process.WaitForExit()
}
foreach ($process in $running) {
    $process.CloseMainWindow() | Out-Null
    if (-not $process.WaitForExit(5000)) { throw 'Image Sorter is still open. Close it and try again.' }
}

if ($Uninstall) {
    # The same name as in src/wallpaper.rs.
    Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' 'Image Sorter Slideshow' -ErrorAction SilentlyContinue
    foreach ($path in $shortcut, $program) {
        if (Test-Path $path) { Remove-Item $path }
    }
    foreach ($name in 'thumbnails', 'wallpapers') {
        $cache = Join-Path $env:LOCALAPPDATA "Image Sorter\$name"
        if (Test-Path $cache) { Remove-Item -Recurse $cache }
    }
    if ((Test-Path $directory) -and -not (Get-ChildItem $directory)) { Remove-Item $directory }
    Write-Host "Uninstalled. Your votes are still in $env:APPDATA\Image Sorter"
    return
}

New-Item -ItemType Directory -Force $directory | Out-Null
Copy-Item (Join-Path $PSScriptRoot 'target\release\image-sorter.exe') $program -Force

$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = $program
$link.WorkingDirectory = $directory
$link.Save()

Write-Host "Installed to $program"
if ($slideshows) { Start-Process $program '--slideshow' }
if ($running) { Start-Process $program }
