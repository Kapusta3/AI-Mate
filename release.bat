@echo off
setlocal
pushd "%~dp0" || exit /b 1
title AI Mate - Release
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\release.ps1"
set "result=%errorlevel%"
popd
pause
exit /b %result%
