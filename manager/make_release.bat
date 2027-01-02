@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i "%~1"=="--help" goto help
cd /d "%~dp0"
if not exist "Cargo.toml" if exist "..\Cargo.toml" cd /d ".."
set "TRIPLE=x86_64-pc-windows-msvc"
set "OUT=release\OZtapM"
set "PACKBASE=release"
set "ARCH=win64"
set "WINDOWSREQ=64-bit Windows 10 or 11"
for %%A in (%*) do if /i "%%~A"=="--x86" (
    set "TRIPLE=i686-pc-windows-msvc"
    set "OUT=release\win32\OZtapM"
    set "PACKBASE=release\win32"
    set "ARCH=win32"
    set "WINDOWSREQ=Windows 10 x86 or compatible 64-bit Windows"
)

if not exist "Cargo.toml" (echo Put this file next to Cargo.toml or in updates. & goto fail)
if not exist "app\src\main.rs" (echo Source code is missing: app\src\main.rs was not found. & goto fail)
where tar >nul 2>&1
if errorlevel 1 (echo Windows tar.exe is missing. & goto fail)
for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyy-MM-dd_HH-mm-ss-fff"') do set "STAMP=%%i"
if not defined STAMP (echo Could not create a backup timestamp. & goto fail)

rem apply_update already saved exactly the files being replaced. Do not
rem compress the whole project a second time while applying an update.
set "BACKUP="
if /i "%~1"=="--from-update" if defined OZTAP_UPDATE_BACKUP if exist "%OZTAP_UPDATE_BACKUP%\app" if exist "%OZTAP_UPDATE_BACKUP%\engine" set "BACKUP=%OZTAP_UPDATE_BACKUP%"
if defined BACKUP goto backup_done

echo.
echo [1/3] Backing up source and embedded build assets only...
echo Songs, skins, archives, old updates and build output are NOT copied.
if not exist "backups" mkdir "backups"
if not exist "backups" (echo Cannot create the backup folder. & goto fail)
set "BACKUP=backups\source_%STAMP%.zip"
if exist "%BACKUP%" (echo Backup already exists. Please try again. & goto fail)
rem Allowlist, not an exclusion list: unrelated multi-GB files never enter
rem this archive. app/assets is needed by include_bytes at compile time.
set "BACKUPFILES=Cargo.toml Cargo.lock src app/Cargo.toml app/src app/assets"
if exist "examples" set "BACKUPFILES=%BACKUPFILES% examples"
if exist "app\build.rs" set "BACKUPFILES=%BACKUPFILES% app/build.rs"
if exist "app\app.rc" set "BACKUPFILES=%BACKUPFILES% app/app.rc"
if exist "README.md" set "BACKUPFILES=%BACKUPFILES% README.md"
if exist ".gitignore" set "BACKUPFILES=%BACKUPFILES% .gitignore"
if exist "make_release.bat" set "BACKUPFILES=%BACKUPFILES% make_release.bat"
if exist "apply_update.bat" set "BACKUPFILES=%BACKUPFILES% apply_update.bat"
if exist "publish_github_release.bat" set "BACKUPFILES=%BACKUPFILES% publish_github_release.bat"
if exist "make_release_32bit.bat" set "BACKUPFILES=%BACKUPFILES% make_release_32bit.bat"
tar -a -c -f "%BACKUP%" %BACKUPFILES%
if errorlevel 1 (echo Source backup failed. No build was started. & goto fail)
echo Source backup ready: %BACKUP%
if /i "%~1"=="--backup-only" exit /b 0
goto build

:backup_done
echo.
echo [1/3] Using the updater's changed-file backup: %BACKUP%
echo No second project backup is needed.

:build
if "%ARCH%"=="win32" (
    findstr /c:"pe-i386" "app\build.rs" >nul 2>&1
    if errorlevel 1 (
        echo First apply updates\build.rs to app\build.rs using the Python manager.
        echo This fixes the Windows icon resource architecture for 32-bit linking.
        goto fail
    )
)
where cargo >nul 2>&1
if errorlevel 1 (echo Rust is not installed. Get it from https://rustup.rs & goto fail)
where rustup >nul 2>&1
if errorlevel 1 (echo rustup is missing. Install the Rust toolchain first. & goto fail)
rem Songs and skins are still included in the playable release ZIP.
set "ASSETS=assets"
if not exist "assets\maps" set "ASSETS=dist\win-x64\assets"
if not exist "%ASSETS%\maps" (echo No songs folder found. & goto fail)
set "SKINS=skins"
if not exist "skins" set "SKINS=dist\win-x64\skins"
if not exist "%SKINS%" (echo No skins folder found. & goto fail)

echo.
echo [2/3] Building the game for %TRIPLE%. This can take a few minutes...
set "RUSTFLAGS=-C target-feature=+crt-static"
set "CARGO_ENCODED_RUSTFLAGS="
call rustup target add %TRIPLE%
if errorlevel 1 (echo Could not prepare the Windows target. & goto fail)
call cargo rustc -p oztapm-app --bin oztapm --release --locked --target %TRIPLE% --target-dir target -- -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup
if errorlevel 1 (echo The build failed. Read the errors above. & goto fail)

echo.
echo [3/3] Packing the release...
rem Preserve previous ZIPs and any portable player data. Refresh only the
rem executable and bundled assets; never recursively delete release.
if not exist "%OUT%" mkdir "%OUT%"
if not exist "%OUT%" (echo Cannot create the release folder. & goto fail)
copy /y "target\%TRIPLE%\release\oztapm.exe" "%OUT%\" >nul || goto fail
robocopy "%ASSETS%" "%OUT%\assets" /e /r:1 /w:1 /xf *~ delete.mp3 stage3-01.osu /njh /njs /nfl /ndl /np >nul
if errorlevel 8 (echo Could not copy the songs. & goto fail)
robocopy "%SKINS%" "%OUT%\skins" /e /r:1 /w:1 /xf *~ *.hashi-* /xd backup /njh /njs /nfl /ndl /np >nul
if errorlevel 8 (echo Could not copy the skins. & goto fail)
> "%OUT%\README.txt" echo Extract the whole zip first, then double-click oztapm.exe.
>>"%OUT%\README.txt" echo Keep it next to the assets and skins folders. Needs %WINDOWSREQ%.
if "%ARCH%"=="win32" >>"%OUT%\README.txt" echo Use manual updates only. The existing in-game updater targets 64-bit releases.
rem Never distribute a test player's OZtap DATA or an old version marker.
rem The GitHub publisher stamps the chosen release version separately.
tar -a -c -f "release\OZtapM-%ARCH%_%STAMP%.zip" --exclude=*~ --exclude=*.hashi-* --exclude=delete.mp3 --exclude=stage3-01.osu --exclude=backup -C "%PACKBASE%" OZtapM/oztapm.exe OZtapM/assets OZtapM/skins OZtapM/README.txt
if errorlevel 1 (echo Could not create the release zip. & goto fail)

echo.
echo DONE
echo Send players: release\OZtapM-%ARCH%_%STAMP%.zip
echo Backup:       %BACKUP%
pause
exit /b 0

:fail
echo.
echo Release was not created. Any previous release ZIPs were kept.
pause
exit /b 1

:help
echo Build and package OZtapM for Windows x64.
echo Run next to Cargo.toml or directly from the updates folder.
echo Backups contain source and embedded app/assets, NOT songs or skins.
echo --backup-only creates only this small source ZIP without building.
echo --from-update reuses the backup made by the companion updater.
echo --x86 builds the 32-bit GAME, keeping x64 output separate.
echo Source ZIPs are not complete playable releases or full disk backups.
exit /b 0
