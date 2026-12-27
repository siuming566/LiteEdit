@echo off
setlocal
reg delete "HKCU\Software\Classes\*\shell\LiteEdit" /f >nul 2>&1
reg delete "HKCU\Software\Classes\Directory\shell\LiteEdit" /f >nul 2>&1
reg delete "HKCU\Software\Classes\Directory\Background\shell\LiteEdit" /f >nul 2>&1
echo Removed "Open with LiteEdit" context menu entries for current user.
if /i not "%~1"=="--silent" pause
exit /b 0
