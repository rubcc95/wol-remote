@echo off
setlocal
REM Instala wolr (CLI de Vegadeo Remote) en Windows ejecutando install.ps1 via PowerShell.
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm 'https://raw.githubusercontent.com/rubcc95/wol-remote/main/scripts/install.ps1' | iex"
endlocal
