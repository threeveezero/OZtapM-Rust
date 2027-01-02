@echo off
setlocal
rem Put this file in the project folder, next to Cargo.toml, and double-click it.
cd /d "%~dp0"
set "TRIPLE=x86_64-pc-windows-msvc"
set "OUT=release\OZtapM"

where cargo >nul 2>&1 || (echo Rust is not installed. Get it from https://rustup.rs & goto fail)
if not exist "Cargo.toml" (echo Put this file next to Cargo.toml. & goto fail)
if not exist "app\src\main.rs" (echo Source code is missing: app\src\main.rs was not found. & goto fail)

rem Songs and skins: use the project folders, or the old dist copy.
set "ASSETS=assets"
if not exist "assets\maps" set "ASSETS=dist\win-x64\assets"
if not exist "%ASSETS%\maps" (echo No songs folder found. & goto fail)
set "SKINS=skins"
if not exist "skins" set "SKINS=dist\win-x64\skins"
if not exist "%SKINS%" (echo No skins folder found. & goto fail)

for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyy-MM-dd_HH-mm-ss"') do set "STAMP=%%i"

echo.
echo [1/3] Backing up the project...
if not exist "backups" mkdir "backups"
set "SKIPDIST=--exclude=dist"
if not "%ASSETS%"=="assets" set "SKIPDIST="
if not "%SKINS%"=="skins" set "SKIPDIST="
tar -a -c -f "backups\project_%STAMP%.zip" --exclude=target --exclude=backups --exclude=release --exclude="OZtap DATA" %SKIPDIST% .
if errorlevel 1 (echo Backup failed. & goto fail)

echo.
echo [2/3] Building the game. This can take a few minutes...
rem crt-static: players do not need VCRUNTIME140.dll. SUBSYSTEM: no console window.
set "RUSTFLAGS=-C target-feature=+crt-static"
rustup target add %TRIPLE% >nul 2>&1
cargo rustc -p oztapm-app --bin oztapm --release --target %TRIPLE% -- -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup
if errorlevel 1 (echo The build failed. Read the errors above. & goto fail)

echo.
echo [3/3] Packing the release...
if exist "release" rmdir /s /q "release"
if exist "release" (echo Close the game and any open release folder, then retry. & goto fail)
mkdir "%OUT%"
copy /y "target\%TRIPLE%\release\oztapm.exe" "%OUT%\" >nul || goto fail
robocopy "%ASSETS%" "%OUT%\assets" /e /xf *~ delete.mp3 stage3-01.osu /njh /njs /nfl /ndl >nul
if errorlevel 8 (echo Could not copy the songs. & goto fail)
robocopy "%SKINS%" "%OUT%\skins" /e /xf *~ *.hashi-* /xd backup /njh /njs /nfl /ndl >nul
if errorlevel 8 (echo Could not copy the skins. & goto fail)
> "%OUT%\README.txt" echo Extract the whole zip first, then double-click oztapm.exe.
>>"%OUT%\README.txt" echo Keep it next to the assets and skins folders. Needs 64-bit Windows 10 or 11.

tar -a -c -f "release\OZtapM-win64_%STAMP%.zip" -C release OZtapM
if errorlevel 1 (echo Could not create the zip. & goto fail)

echo.
echo DONE
echo Send players:  release\OZtapM-win64_%STAMP%.zip
echo Your backup:   backups\project_%STAMP%.zip
pause
exit /b 0

:fail
echo.
echo Release was not created.
pause
exit /b 1
