@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i "%~1"=="--help" goto help
cd /d "%~dp0"
if not exist "Cargo.toml" if exist "..\Cargo.toml" cd /d ".."

if not exist "app\src\main.rs" (echo Put this file next to Cargo.toml or in updates. & goto fail)
set "BUILDER=make_release.bat"
rem Use the staged faster builder without replacing either active BAT file.
if exist "updates\make_release.bat" set "BUILDER=updates\make_release.bat"
if not exist "%BUILDER%" (echo make_release.bat is missing. & goto fail)
if not exist "updates" (echo The updates folder is missing. & goto fail)
if exist "updates\*(*).*" (echo Rename numbered download copies to their original filenames first. & goto fail)
set "HASUPDATES="
for %%F in ("updates\*.rs" "updates\*.wgsl" "updates\*.ogg" "updates\*.png" "updates\Cargo.toml") do if exist "%%F" set "HASUPDATES=1"
if not defined HASUPDATES (echo No source or asset updates found. BAT files are left here for manual use. & goto fail)
for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyy-MM-dd_HH-mm-ss-fff"') do set "STAMP=%%i"
if not defined STAMP (echo Could not create a backup timestamp. & goto fail)
set "OLD=backups\before_update_%STAMP%"
if exist "%OLD%" (echo Backup already exists. Please try again. & goto fail)
mkdir "%OLD%\app" "%OLD%\engine" "%OLD%\sounds" "%OLD%\art" "%OLD%\manifest" || goto fail

echo.
echo Backing up only files replaced by this update: %OLD%
echo No songs, skins, archives or old update folders will be backed up.
for %%F in ("updates\*.rs" "updates\*.wgsl" "updates\*.ogg" "updates\*.png" "updates\Cargo.toml") do if exist "%%F" call :apply "%%~nxF" || goto restore

set "OZTAP_UPDATE_BACKUP=%OLD%"
call "%BUILDER%" --from-update
if errorlevel 1 goto restore

set "APPLIED=updates\applied_%STAMP%"
mkdir "%APPLIED%" || goto archive_failed
for %%F in ("updates\*.rs" "updates\*.wgsl" "updates\*.ogg" "updates\*.png" "updates\Cargo.toml") do if exist "%%F" move /y "%%F" "%APPLIED%\" >nul || goto archive_failed
echo Update applied. Old files: %OLD%
echo BAT files remain in updates and are not installed automatically.
exit /b 0

:archive_failed
echo The build succeeded, but some staged files could not be archived.
echo The update is installed. Do not apply it again until you check updates.
echo Old files: %OLD%
pause
exit /b 1

:restore
echo.
echo Update failed. Restoring only the files this update replaced...
set "RESTORE_FAILED="
for %%K in (app engine sounds art manifest) do call :restore_kind %%K
if exist "%OLD%\new_files.txt" for /f "usebackq delims=" %%F in ("%OLD%\new_files.txt") do call :remove_new "%%F"
if defined RESTORE_FAILED goto restore_failed
echo Previous source files restored. New files remain in updates.
goto fail

:restore_failed
echo Some files could not be restored. Close the game and inspect: %OLD%
echo The original backup is kept. Nothing in it was deleted.
goto fail

:fail
echo.
pause
exit /b 1

:apply
set "NAME=%~1"
set "DEST=app\src"
set "KIND=app"
if exist "src\%NAME%" set "DEST=src"
if /i "%NAME%"=="lib.rs" set "DEST=src"
if /i "%NAME:~0,6%"=="mania_" set "DEST=src"
if "%DEST%"=="src" set "KIND=engine"
if /i "%~x1"==".ogg" set "DEST=app\assets\sounds"
if /i "%~x1"==".ogg" set "KIND=sounds"
if /i "%~x1"==".png" set "DEST=app\assets"
if /i "%~x1"==".png" set "KIND=art"
if /i "%NAME%"=="Cargo.toml" set "DEST=app"
if /i "%NAME%"=="Cargo.toml" set "KIND=manifest"
if not exist "%DEST%" mkdir "%DEST%" || exit /b 1
if exist "%DEST%\%NAME%" (
    copy /y "%DEST%\%NAME%" "%OLD%\%KIND%\" >nul || exit /b 1
) else (
    >>"%OLD%\new_files.txt" echo %DEST%\%NAME%
    if errorlevel 1 exit /b 1
)
copy /y "updates\%NAME%" "%DEST%\" >nul || exit /b 1
echo   %DEST%\%NAME%
exit /b 0

:restore_kind
set "DEST=app\src"
if "%~1"=="engine" set "DEST=src"
if "%~1"=="sounds" set "DEST=app\assets\sounds"
if "%~1"=="art" set "DEST=app\assets"
if "%~1"=="manifest" set "DEST=app"
for /f "eol=| delims=" %%F in ('dir /b /a-d "%OLD%\%~1" 2^>nul') do copy /y "%OLD%\%~1\%%F" "%DEST%\" >nul || set "RESTORE_FAILED=1"
exit /b 0

:remove_new
if not exist "%~1" exit /b 0
del /q "%~1"
if exist "%~1" set "RESTORE_FAILED=1"
exit /b 0

:help
echo Apply staged files, then build a Windows release with a changed-file backup.
echo Run directly from updates or copy both BATs to the project root manually.
echo Files in updates are applied; BATs and TXT instructions stay untouched.
echo Failed builds restore replaced source files and remove newly added files.
exit /b 0
