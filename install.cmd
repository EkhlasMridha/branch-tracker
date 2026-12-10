@echo off
rem Double-click friendly wrapper: runs install.ps1 without changing the execution policy.
rem Pass arguments through, e.g.  install.cmd -Uninstall
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
set EXITCODE=%ERRORLEVEL%
if "%~1"=="" pause
exit /b %EXITCODE%
