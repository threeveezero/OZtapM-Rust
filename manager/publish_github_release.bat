@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i "%~1"=="--help" goto help
cd /d "%~dp0"
rem Works both inside updates and next to Cargo.toml after a manual copy.
if not exist "Cargo.toml" if exist "..\Cargo.toml" cd /d ".."
set "REPO=threeveezero/OZtapM-Rust"

echo.
echo OZtapM - Publish a Windows x64 release to GitHub
echo Repository: %REPO%
echo This uploads a release ZIP only. It does not push source code.
echo.
if not exist "Cargo.toml" (echo Run this from the project or its updates folder. & goto fail)
if not exist "app\src\main.rs" (echo The project source folder is missing. & goto fail)
where gh >nul 2>&1
if errorlevel 1 (
    echo GitHub CLI is missing. Install it from https://cli.github.com/
    echo Then open a terminal and run: gh auth login
    goto fail
)
gh auth status >nul 2>&1
if errorlevel 1 (
    echo Sign in first: open a terminal and run gh auth login
    echo Then double-click this BAT again. Do not put a token in this file.
    goto fail
)
gh repo view "%REPO%" --json nameWithOwner --jq .nameWithOwner
if errorlevel 1 (
    echo Cannot access the repository. Check your connection and GitHub account.
    goto fail
)

echo.
echo Recent releases:
gh release list --repo "%REPO%" --limit 5
if errorlevel 1 (echo Could not read releases. Nothing was uploaded. & goto fail)
echo.
set "TAG="
set /p "TAG=New version tag, for example v0.1.1: "
rem Validate via the environment, never interpolate untrusted input into code.
powershell -NoProfile -Command "if ($env:TAG -cmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') { exit 0 }; exit 1"
if errorlevel 1 (echo Use a version in the form v0.1.1 with numbers only. & goto fail)
gh release view "%TAG%" --repo "%REPO%" >nul 2>&1
if not errorlevel 1 (
    echo A release already exists for %TAG%. Choose a new version.
    echo Existing releases and files will not be overwritten.
    goto fail
)

echo.
echo 1. Build and package a fresh Windows release with make_release.bat
echo 2. Use the newest existing release\OZtapM-win64_*.zip
echo 3. Cancel
choice /c 123 /n /m "Choose [1/2/3]: "
if errorlevel 3 goto cancelled
if errorlevel 2 goto find_zip
if errorlevel 1 goto build
goto cancelled

:build
set "BUILDER=make_release.bat"
if exist "updates\make_release.bat" set "BUILDER=updates\make_release.bat"
if not exist "%BUILDER%" (echo make_release.bat is missing. & goto fail)
echo Build script: %BUILDER%
echo The staged fast builder backs up source only and keeps previous ZIPs.
choice /c YN /n /m "Run make_release.bat now? [Y/N]: "
if errorlevel 2 goto cancelled
if not errorlevel 1 goto cancelled
call "%BUILDER%"
if errorlevel 1 (echo Build failed. Nothing was uploaded. & goto fail)

:find_zip
set "ZIP="
for /f "usebackq delims=" %%F in (`powershell -NoProfile -Command "Get-ChildItem -LiteralPath 'release' -Filter 'OZtapM-win64_*.zip' -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1 -ExpandProperty FullName"`) do set "ZIP=%%F"
if not defined ZIP (echo No Windows release ZIP found. Run again and choose build. & goto fail)
if not exist "%ZIP%" (echo The release ZIP is missing. & goto fail)
powershell -NoProfile -Command "try { Add-Type -AssemblyName System.IO.Compression.FileSystem; $zip = [IO.Compression.ZipFile]::OpenRead($env:ZIP); try { if ($null -eq $zip.GetEntry('OZtapM/oztapm.exe')) { throw 'Missing OZtapM/oztapm.exe' }; if (-not ($zip.Entries.FullName -like 'OZtapM/assets/*')) { throw 'Missing assets' }; if (-not ($zip.Entries.FullName -like 'OZtapM/skins/*')) { throw 'Missing skins' } } finally { $zip.Dispose() }; Get-Item -LiteralPath $env:ZIP | Select-Object Name, Length, LastWriteTime | Format-List; exit 0 } catch { Write-Host ('Invalid release ZIP: ' + $_.Exception.Message); exit 1 }"
if errorlevel 1 goto fail
echo.
echo Upload: "%ZIP%"
echo Release: https://github.com/%REPO%/releases/tag/%TAG%
echo A missing Git tag will be created from the repository default branch.
echo Make sure that branch contains the source for this build.
echo This will publish the release and mark it as the latest version.
choice /c YN /n /m "Publish this Windows release? [Y/N]: "
if errorlevel 2 goto cancelled
if not errorlevel 1 goto cancelled

rem Store the chosen release version inside the ZIP so the in-game updater
rem compares the installed version correctly after manual extraction too.
powershell -NoProfile -Command "try { Add-Type -AssemblyName System.IO.Compression; Add-Type -AssemblyName System.IO.Compression.FileSystem; $zip = [IO.Compression.ZipFile]::Open($env:ZIP, [IO.Compression.ZipArchiveMode]::Update); try { $old = $zip.GetEntry('OZtapM/.oztapm-version'); if ($old) { $old.Delete() }; $entry = $zip.CreateEntry('OZtapM/.oztapm-version'); $writer = New-Object IO.StreamWriter($entry.Open()); try { $writer.Write($env:TAG) } finally { $writer.Dispose() } } finally { $zip.Dispose() }; exit 0 } catch { Write-Host ('Could not stamp the release version: ' + $_.Exception.Message); exit 1 }"
if errorlevel 1 goto fail

rem Stage the upload as a draft so an upload failure leaves nothing public.
gh release create "%TAG%" --repo "%REPO%" --draft --title "OZtapM %TAG% - Windows x64" --notes "Windows x64 portable release. Extract the complete ZIP and run OZtapM/oztapm.exe. Keep the assets and skins folders beside the executable. Requires 64-bit Windows 10 or 11."
if errorlevel 1 (echo Could not create the draft release. Nothing else will be changed. & goto fail)
gh release upload "%TAG%" "%ZIP%" --repo "%REPO%"
if errorlevel 1 goto draft_failed
gh release edit "%TAG%" --repo "%REPO%" --draft=false --latest
if errorlevel 1 goto draft_failed
echo.
echo Published successfully:
echo https://github.com/%REPO%/releases/tag/%TAG%
pause
exit /b 0

:draft_failed
echo.
echo Upload or publication did not complete. Check the release on GitHub:
echo https://github.com/%REPO%/releases
echo A draft may remain. Inspect it there before publishing or deleting it.
echo No existing release assets were overwritten.
goto fail

:cancelled
echo Cancelled. Nothing was uploaded.
pause
exit /b 0

:fail
echo.
echo Release publication did not complete. Read the message above.
pause
exit /b 1

:help
echo Publish a Windows release ZIP to threeveezero/OZtapM-Rust.
echo Run from the project root or its updates folder by double-clicking.
echo Requires GitHub CLI, gh auth login, and repository write access.
echo Choose a fresh build or the newest existing release ZIP.
echo Only new version tags in vMAJOR.MINOR.PATCH form are accepted.
echo Upload is manual and requires confirmation. Source code is not pushed.
exit /b 0
