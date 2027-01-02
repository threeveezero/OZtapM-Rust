@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem Builds the 32-bit Rust GAME, not the Python manager.
if /i "%~1"=="--help" goto help
cd /d "%~dp0"
if not exist "Cargo.toml" if exist "..\Cargo.toml" cd /d ".."
set "BUILDER=make_release.bat"
if exist "manager\make_release.bat" set "BUILDER=manager\make_release.bat"
if exist "updates\make_release.bat" set "BUILDER=updates\make_release.bat"
if not exist "%BUILDER%" (echo Missing companion make_release.bat. & goto fail)
findstr /c:"i686-pc-windows-msvc" "%BUILDER%" >nul
if errorlevel 1 (echo Use the new companion make_release.bat from updates. & goto fail)
call "%BUILDER%" %* --x86
exit /b %errorlevel%
:fail
pause
exit /b 1
:help
echo Build and package the 32-bit OZtapM Rust game using i686-pc-windows-msvc.
echo Needs MSVC x86 C++ Build Tools and the staged app/build.rs icon fix.
echo Output EXE: release\win32\OZtapM\oztapm.exe
echo Output ZIP: release\OZtapM-win32_TIMESTAMP.zip
echo Existing 64-bit game builds and release ZIPs are kept.
exit /b 0
