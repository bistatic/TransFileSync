@echo off
REM TransFileSync v1.2.5 Build Script
REM Prerequisites: Rust (rustup), Node.js, Android NDK (for Android build)
REM Install Rust: https://rustup.rs

echo === Building TransFileSync v1.2.5 ===

REM 1. Build Vue frontend
echo [1/4] Building Vue frontend...
cd /d "%~dp0windows"
call npm install
call npm run build
if %errorlevel% neq 0 exit /b %errorlevel%

REM 2. Build Windows EXE (requires Rust)
echo [2/4] Building Windows EXE with Tauri...
call npx tauri build --no-bundle
if %errorlevel% neq 0 exit /b %errorlevel%

REM 3. Copy Windows EXE to dist-portable
echo [3/4] Copying EXE to dist-portable...
copy /y "%~dp0target\release\transfile-windows.exe" "%~dp0dist-portable\TransFileSync.exe"

REM 4. Android APK (requires Android NDK)
echo [4/4] Building Android APK...
echo  NOTE: For Android, run these steps manually:
echo    1. Set NDK env vars (see README.md)
echo    2. cd /d "%~dp0android"
echo    3. gradlew :app:assembleDebug
echo    4. copy app\build\outputs\apk\debug\app-debug.apk dist-portable\

echo === Build complete ===
pause
