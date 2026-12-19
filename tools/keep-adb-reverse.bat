@echo off
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0keep-adb-reverse.ps1" %*
if errorlevel 1 pause
