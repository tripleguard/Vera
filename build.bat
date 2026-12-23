@echo off
setlocal
cd /d "%~dp0"
if defined CARGO_TARGET_DIR for %%I in ("%CARGO_TARGET_DIR%") do set "CARGO_TARGET_DIR=%%~fI"

if not exist "ui\node_modules\vite" (
    call npm --prefix ui ci || exit /b 1
)
call npm --prefix ui run build:app || exit /b 1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\prepare_msvc_runtime.ps1 || exit /b 1

set "VERA_RUST_EXE=%~dp0ui\src-tauri\target\release\vera.exe"
if defined CARGO_TARGET_DIR set "VERA_RUST_EXE=%CARGO_TARGET_DIR%\release\vera.exe"
node scripts\stage_rust_release.cjs "%VERA_RUST_EXE%" || exit /b 1

echo Compile the Windows installer with Inno Setup: ISCC.exe vera.iss
