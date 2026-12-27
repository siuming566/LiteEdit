@echo off
setlocal
set "EXE=%~dp0LiteEdit.exe"
if not exist "%EXE%" (
    echo Error: LiteEdit.exe not found next to install.bat ^("%EXE%"^)
    exit /b 1
)

reg add "HKCU\Software\Classes\*\shell\LiteEdit" /ve /d "Open with LiteEdit" /f >nul
if errorlevel 1 goto :err
reg add "HKCU\Software\Classes\*\shell\LiteEdit" /v "Icon" /d "%EXE%" /f >nul
reg add "HKCU\Software\Classes\*\shell\LiteEdit\command" /ve /d "\"%EXE%\" \"%%1\"" /f >nul

reg add "HKCU\Software\Classes\Directory\shell\LiteEdit" /ve /d "Open with LiteEdit" /f >nul
if errorlevel 1 goto :err
reg add "HKCU\Software\Classes\Directory\shell\LiteEdit" /v "Icon" /d "%EXE%" /f >nul
reg add "HKCU\Software\Classes\Directory\shell\LiteEdit\command" /ve /d "\"%EXE%\" \"%%V\"" /f >nul

reg add "HKCU\Software\Classes\Directory\Background\shell\LiteEdit" /ve /d "Open with LiteEdit" /f >nul
if errorlevel 1 goto :err
reg add "HKCU\Software\Classes\Directory\Background\shell\LiteEdit" /v "Icon" /d "%EXE%" /f >nul
reg add "HKCU\Software\Classes\Directory\Background\shell\LiteEdit\command" /ve /d "\"%EXE%\" \"%%V\"" /f >nul

echo Installed "Open with LiteEdit" context menu entries for current user.
echo   Executable: %EXE%
if /i not "%~1"=="--silent" pause
exit /b 0

:err
echo Error: Failed to write registry entries under HKCU\Software\Classes.
if /i not "%~1"=="--silent" pause
exit /b 1
