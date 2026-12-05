@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

where npm >nul 2>nul || (echo Node.js not found: https://nodejs.org & goto fail)
where cargo >nul 2>nul || (echo Rust not found: https://rustup.rs & goto fail)

rem The window runs the editing rules as WebAssembly: install the tools once.
rustup target list --installed | findstr /c:"wasm32-unknown-unknown" >nul || (rustup target add wasm32-unknown-unknown || goto fail)
where wasm-bindgen >nul 2>nul || (echo Installing the WebAssembly tool... & cargo install wasm-bindgen-cli --version 0.2.130 || goto fail)

if not exist node_modules (
  echo Installing packages...
  call npm install || goto fail
)

echo Building Intertext...
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\make-ico.ps1" >nul 2>nul
call npm run tauri build || goto fail
rem Claude Desktop's MCP server runs a copy, so a running copy never blocks this build.
if not exist "%LOCALAPPDATA%\Intertext\mcp" mkdir "%LOCALAPPDATA%\Intertext\mcp"
copy /y "target\release\intertext.exe" "%LOCALAPPDATA%\Intertext\mcp\intertext.exe" >nul 2>nul || echo Note: the MCP copy is in use, it updates once Claude restarts.
echo Ready: target\release\intertext.exe
if not "%~1"=="nopause" pause
exit /b 0

:fail
echo Build failed.
if not "%~1"=="nopause" pause
exit /b 1
