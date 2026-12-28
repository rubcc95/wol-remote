# Installs wolr (Vegadeo Remote CLI) on Windows from the latest GitHub release.
$ErrorActionPreference = "Stop"

$Repo = if ($env:WOLR_REPO) { $env:WOLR_REPO } else { "rubcc95/wol-remote" }
$Asset = "wolr-windows-x86_64.exe"
$InstallDir = if ($env:WOLR_INSTALL_DIR) { $env:WOLR_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\wolr" }
$Dest = Join-Path $InstallDir "wolr.exe"
$Url = "https://github.com/$Repo/releases/download/latest/$Asset"

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "Downloading wolr from: $Url"
Invoke-WebRequest -Uri $Url -OutFile $Dest -UseBasicParsing

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$Entries = if ($UserPath) { $UserPath -split ";" | Where-Object { $_ -ne "" } } else { @() }

if ($Entries -notcontains $InstallDir) {
    $NewPath = (@($Entries) + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
    Write-Host "Added to user PATH: $InstallDir"
    Write-Host "Restart any already-open terminal to use 'wolr'."
} else {
    Write-Host "$InstallDir is already in your user PATH."
}

Write-Host "Installed successfully to: $Dest"
Write-Host "Run: wolr --help"
