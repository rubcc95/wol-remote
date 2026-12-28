@echo off
setlocal
REM Installs wolr (Vegadeo Remote CLI) on Windows by running install.ps1 via PowerShell.
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm 'https://raw.githubusercontent.com/rubcc95/wol-remote/main/scripts/install.ps1' | iex"
endlocal
