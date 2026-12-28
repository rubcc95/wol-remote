# Instala wolr (CLI de Vegadeo Remote) en Windows desde la última release de GitHub.
$ErrorActionPreference = "Stop"

$Repo = if ($env:WOLR_REPO) { $env:WOLR_REPO } else { "rubcc95/wol-remote" }
$Asset = "wolr-windows-x86_64.exe"
$InstallDir = if ($env:WOLR_INSTALL_DIR) { $env:WOLR_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\wolr" }
$Dest = Join-Path $InstallDir "wolr.exe"
$Url = "https://github.com/$Repo/releases/download/latest/$Asset"

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "Descargando wolr desde: $Url"
Invoke-WebRequest -Uri $Url -OutFile $Dest -UseBasicParsing

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$Entries = if ($UserPath) { $UserPath -split ";" | Where-Object { $_ -ne "" } } else { @() }

if ($Entries -notcontains $InstallDir) {
    $NewPath = (@($Entries) + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
    Write-Host "Añadido al PATH de usuario: $InstallDir"
    Write-Host "Si ya tenías otra terminal abierta, reiníciala para usar 'wolr'."
} else {
    Write-Host "$InstallDir ya está en el PATH de usuario."
}

Write-Host "Instalado correctamente en: $Dest"
Write-Host "Ejecuta: wolr --help"
