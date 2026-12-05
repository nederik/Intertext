@echo off
setlocal
cd /d "%~dp0"
set "EXE=%~dp0target\release\intertext.exe"
if exist "%EXE%" goto run

echo Building Intertext for the first time, this can take a few minutes...
call "%~dp0Intertext Rebuild.bat" nopause || exit /b 1

:run
start "" "%EXE%"
