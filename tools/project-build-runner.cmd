@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0project-build-runner.ps1" "%~1"
exit /b %ERRORLEVEL%
