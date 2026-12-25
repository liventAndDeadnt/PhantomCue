[CmdletBinding()]
param(
    [switch]$PurgeData,
    [switch]$KeepData
)

$ErrorActionPreference = "Stop"

# 1. Stop running PhantomCue instances first.
$running = Get-Process -Name "phantomcue" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Closing running PhantomCue instance..." -ForegroundColor Yellow
    $running | Stop-Process -Force
    Start-Sleep -Milliseconds 300
}

$installDir = Join-Path $env:LOCALAPPDATA "Programs\PhantomCue"
$startShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\PhantomCue.lnk"
$desktopShortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "PhantomCue.lnk"
$dataDir = Join-Path $env:APPDATA "PhantomCue"

# 2. Remove shortcuts.
foreach ($lnk in @($startShortcut, $desktopShortcut)) {
    if (Test-Path $lnk) {
        Remove-Item -Path $lnk -Force
        Write-Host "Removed shortcut: $lnk"
    }
}

# 3. Remove install folder.
if (Test-Path $installDir) {
    Remove-Item -Path $installDir -Recurse -Force
    Write-Host "Removed application directory: $installDir"
}

# 4. Clean User PATH entry if previously added.
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath) {
    $parts = $userPath -split ";"
    if ($parts -contains $installDir) {
        $cleaned = ($parts | Where-Object { $_ -ne "" -and $_ -ne $installDir }) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $cleaned, "User")
        Write-Host "Removed $installDir from User PATH."
    }
}

# 5. Optional removal of saved config & script (%APPDATA%\PhantomCue).
if (Test-Path $dataDir) {
    $shouldPurge = $false
    if ($PurgeData) {
        $shouldPurge = $true
    } elseif (-not $KeepData -and [Environment]::UserInteractive) {
        $ans = Read-Host "Also delete saved settings and script in '$dataDir'? [y/N]"
        if ($ans -match '^(y|yes)$') {
            $shouldPurge = $true
        }
    }

    if ($shouldPurge) {
        Remove-Item -Path $dataDir -Recurse -Force
        Write-Host "Removed user data: $dataDir" -ForegroundColor Yellow
    } else {
        Write-Host "Kept saved settings and script at: $dataDir"
    }
}

Write-Host ""
Write-Host "PhantomCue uninstalled." -ForegroundColor Green
