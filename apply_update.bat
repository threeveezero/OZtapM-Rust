@echo off
setlocal
rem Put this next to Cargo.toml and make_release.bat.
rem Drop the new .rs files into the "updates" folder, then double-click this.
cd /d "%~dp0"

if not exist "app\src\main.rs" (echo Put this file in the project folder, next to Cargo.toml. & goto fail)
if not exist "make_release.bat" (echo make_release.bat is missing. Put it next to this file. & goto fail)
if not exist "updates" mkdir "updates"
if exist "updates\*(*).*" (echo A file is named like "main (1).rs". Rename it to "main.rs" first. & goto fail)
if not exist "updates\*.rs" if not exist "updates\*.wgsl" if not exist "updates\*.ogg" if not exist "updates\*.png" if not exist "updates\Cargo.toml" (echo The "updates" folder is empty. Put the new files in it, then run this again. & goto fail)

for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyy-MM-dd_HH-mm-ss"') do set "STAMP=%%i"
set "OLD=backups\before_update_%STAMP%"
mkdir "%OLD%" || goto fail

echo Applying the update. Old files are saved to %OLD% ...
mkdir "%OLD%\app" "%OLD%\engine" "%OLD%\sounds" "%OLD%\art" "%OLD%\manifest" || goto fail
if not exist "app\assets\sounds" mkdir "app\assets\sounds"
for %%F in ("updates\*.rs" "updates\*.wgsl" "updates\*.ogg" "updates\*.png" "updates\Cargo.tom?") do call :apply "%%~nxF" || goto restore

call "make_release.bat"
if errorlevel 1 goto restore

mkdir "updates\applied_%STAMP%"
move /y "updates\*.rs" "updates\applied_%STAMP%\" >nul 2>&1
move /y "updates\*.wgsl" "updates\applied_%STAMP%\" >nul 2>&1
move /y "updates\*.ogg" "updates\applied_%STAMP%\" >nul 2>&1
move /y "updates\*.png" "updates\applied_%STAMP%\" >nul 2>&1
move /y "updates\Cargo.toml" "updates\applied_%STAMP%\" >nul 2>&1
exit /b 0

:restore
echo.
echo The update did not build, so the old files are being put back...
copy /y "%OLD%\app\*.*" "app\src\" >nul 2>&1
copy /y "%OLD%\engine\*.*" "src\" >nul 2>&1
copy /y "%OLD%\sounds\*.*" "app\assets\sounds\" >nul 2>&1
copy /y "%OLD%\art\*.*" "app\assets\" >nul 2>&1
copy /y "%OLD%\manifest\*.*" "app\" >nul 2>&1
if exist "%OLD%\new_files.txt" for /f "usebackq delims=" %%F in ("%OLD%\new_files.txt") do del "%%F"
echo Your project is as it was. The new files are still in "updates".

:fail
echo.
pause
exit /b 1

rem Engine files (lib.rs and mania_*) live in src, everything else in app\src.
:apply
set "NAME=%~1"
set "DEST=app\src"
set "KIND=app"
if /i "%NAME%"=="lib.rs" set "DEST=src"
if /i "%NAME:~0,6%"=="mania_" set "DEST=src"
if "%DEST%"=="src" set "KIND=engine"
if /i "%~x1"==".ogg" set "DEST=app\assets\sounds"
if /i "%~x1"==".ogg" set "KIND=sounds"
if /i "%~x1"==".png" set "DEST=app\assets"
if /i "%~x1"==".png" set "KIND=art"
if /i "%NAME%"=="Cargo.toml" set "DEST=app"
if /i "%NAME%"=="Cargo.toml" set "KIND=manifest"
if exist "%DEST%\%NAME%" (
    copy /y "%DEST%\%NAME%" "%OLD%\%KIND%\" >nul || exit /b 1
) else (
    >>"%OLD%\new_files.txt" echo %DEST%\%NAME%
)
copy /y "updates\%NAME%" "%DEST%\" >nul || exit /b 1
echo   %DEST%\%NAME%
exit /b 0
