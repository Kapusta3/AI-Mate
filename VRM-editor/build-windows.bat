@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-windows.ps1"
set "build_exit=%errorlevel%"
if not "%build_exit%"=="0" echo Build failed ^(exit code %build_exit%^).
pause
exit /b %build_exit%
