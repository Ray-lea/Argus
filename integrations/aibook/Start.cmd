@echo off
pwsh.exe -NoLogo -NoProfile -STA -File "%~dp0Watch-Aibook.ps1"
if errorlevel 1 pause
