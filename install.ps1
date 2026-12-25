[CmdletBinding()]
param(
    [switch]$Build,
    [switch]$NoDesktop,
    [switch]$AddToPath
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $MyInvocation.MyCommand.Definition
$releaseExe = Join-Path $repoRoot "target\release\phantomcue.exe"

if ($Build -or -not (Test-Path $releaseExe)) {
    Write-Host "Building PhantomCue (release)..." -ForegroundColor Cyan
    Push-Location $repoRoot
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path $releaseExe)) {
    throw "Release binary not found at $releaseExe"
}

# Stop running PhantomCue instances so Windows does not lock phantomcue.exe during update.
$running = Get-Process -Name "phantomcue" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Closing running PhantomCue instance..." -ForegroundColor Yellow
    $running | Stop-Process -Force
    Start-Sleep -Milliseconds 300
}

$installDir = Join-Path $env:LOCALAPPDATA "Programs\PhantomCue"
$installedExe = Join-Path $installDir "phantomcue.exe"

New-Item -ItemType Directory -Force -Path $installDir | Out-Null
Copy-Item -Path $releaseExe -Destination $installedExe -Force

$ws = New-Object -ComObject WScript.Shell

# 1. Start Menu shortcut (enables launching via Win key + typing PhantomCue)
$startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
New-Item -ItemType Directory -Force -Path $startMenuDir | Out-Null
$startShortcutPath = Join-Path $startMenuDir "PhantomCue.lnk"
$sc = $ws.CreateShortcut($startShortcutPath)
$sc.TargetPath = $installedExe
$sc.WorkingDirectory = $installDir
$sc.IconLocation = "$installedExe,0"
$sc.Description = "PhantomCue Stealth Teleprompter"
$sc.Save()

# 2. Desktop shortcut (unless -NoDesktop is specified)
if (-not $NoDesktop) {
    $desktopDir = [Environment]::GetFolderPath("Desktop")
    $desktopShortcutPath = Join-Path $desktopDir "PhantomCue.lnk"
    $dsc = $ws.CreateShortcut($desktopShortcutPath)
    $dsc.TargetPath = $installedExe
    $dsc.WorkingDirectory = $installDir
    $dsc.IconLocation = "$installedExe,0"
    $dsc.Description = "PhantomCue Stealth Teleprompter"
    $dsc.Save()
}

# 3. Optional User PATH registration
if ($AddToPath) {
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = if ($userPath) { $userPath -split ";" } else { @() }
    if ($parts -notcontains $installDir) {
        $newPath = (($parts | Where-Object { $_ -ne "" }) + $installDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        Write-Host "Added $installDir to User PATH." -ForegroundColor Green
    }
}

$sizeKb = [math]::Round((Get-Item $installedExe).Length / 1KB, 1)
Write-Host ""
Write-Host "PhantomCue installed ($sizeKb KB)" -ForegroundColor Green
Write-Host "Location   : $installedExe"
Write-Host "Start Menu : $startShortcutPath"
if (-not $NoDesktop) {
    Write-Host "Desktop    : $(Join-Path ([Environment]::GetFolderPath('Desktop')) 'PhantomCue.lnk')"
}
Write-Host ""
Write-Host "Press the Win key and type 'PhantomCue' to launch."
