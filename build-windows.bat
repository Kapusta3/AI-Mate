@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0build.ps1"
set "result=%errorlevel%"
if "%result%"=="0" echo Ready: "%~dp0dist\AI-Mate-Windows-x64.zip"
if not "%result%"=="0" echo Build failed with code %result%.
pause
exit /b %result%
