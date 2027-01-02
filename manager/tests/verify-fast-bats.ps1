$ErrorActionPreference = 'Stop'
$updates = Split-Path -Parent $PSScriptRoot
$sandbox = Join-Path $PSScriptRoot ('.sandbox-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $sandbox | Out-Null
function Write-Fixture($root, $relative, $text) {
    $path = Join-Path $root $relative
    [IO.Directory]::CreateDirectory((Split-Path -Parent $path)) | Out-Null
    [IO.File]::WriteAllText($path, $text)
}
function Assert($condition, $message) { if (-not $condition) { throw $message } }
function Run-Bat($root, $arguments) {
    Push-Location $root
    try {
        $previousPreference = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        $result = & cmd.exe /d /c $arguments 2>&1
        $code = $LASTEXITCODE
        $ErrorActionPreference = $previousPreference
        $result | ForEach-Object { Write-Host $_ }
        return $code
    } finally { Pop-Location }
}
try {
    $backupRoot = Join-Path $sandbox 'backup project with spaces'
    foreach ($pair in @(
        @('Cargo.toml','manifest'), @('Cargo.lock','lock'),
        @('src/lib.rs','engine'), @('app/Cargo.toml','app manifest'),
        @('app/src/main.rs','main'), @('app/assets/fonts/font.ttf','embedded'),
        @('app/build.rs','build'), @('app/app.rc','icon resource'),
        @('assets/maps/song.mp3','NOT BACKED UP'), @('skins/skin.ini','NOT BACKED UP'),
        @('game.3ds','NOT BACKED UP'), @('archive.zip','NOT BACKED UP'),
        @('updates/old.rs','NOT BACKED UP'), @('app/OLD-src/old.rs','NOT BACKED UP'),
        @('target/old.exe','NOT BACKED UP'), @('release/old.zip','KEEP'),
        @('OZtap DATA/Profiles/private.dat','PRIVATE')
    )) { Write-Fixture $backupRoot $pair[0] $pair[1] }
    Copy-Item -LiteralPath (Join-Path $updates 'make_release.bat') -Destination $backupRoot
    Assert ((Run-Bat $backupRoot 'make_release.bat --backup-only') -eq 0) 'Source backup failed'
    $zip = @(Get-ChildItem -LiteralPath (Join-Path $backupRoot 'backups') -Filter '*.zip')
    Assert ($zip.Count -eq 1) 'Expected one source ZIP'
    $entries = @(& tar -t -f $zip[0].FullName)
    Assert ($LASTEXITCODE -eq 0) 'Cannot read source ZIP'
    Assert (($entries -contains 'Cargo.toml') -and ($entries -contains 'app/assets/fonts/font.ttf')) 'Source/build assets missing'
    Assert (-not ($entries | Where-Object { $_ -match '^(assets/|skins/|updates/|target/|release/|OZtap DATA/|app/OLD-src/)|\.3ds$|archive\.zip' })) 'Unrelated files entered source backup'
    Assert ((Get-Content -LiteralPath (Join-Path $backupRoot 'release/old.zip') -Raw) -eq 'KEEP') 'Existing release was modified'
    Write-Host 'PASS: allowlisted source backup; archives and private data excluded.'

    # Exercise the real builder with local fake Rust commands. No compilation
    # or internet access, but real copy/ZIP selection and backup reuse.
    $buildRoot = Join-Path $sandbox 'builder'
    foreach ($pair in @(
        @('Cargo.toml','workspace'), @('app/src/main.rs','main'),
        @('assets/maps/chart.osu','chart'), @('assets/maps/stage3-01.osu','placeholder'),
        @('assets/maps/delete.mp3','placeholder audio'), @('skins/default/skin.ini','skin'),
        @('release/previous.zip','KEEP ZIP'),
        @('release/OZtapM/OZtap DATA/Profiles/private.dat','KEEP PRIVATE'),
        @('release/OZtapM/.oztapm-version','v0.0.1')
    )) { Write-Fixture $buildRoot $pair[0] $pair[1] }
    [IO.Directory]::CreateDirectory((Join-Path $buildRoot 'backups/existing/app')) | Out-Null
    [IO.Directory]::CreateDirectory((Join-Path $buildRoot 'backups/existing/engine')) | Out-Null
    Copy-Item -LiteralPath (Join-Path $updates 'make_release.bat') -Destination $buildRoot
    Write-Fixture $buildRoot 'tools/rustup.cmd' "@echo off`r`nexit /b 0`r`n"
    Write-Fixture $buildRoot 'tools/cargo.cmd' "@echo off`r`nmkdir target\x86_64-pc-windows-msvc\release >nul 2>&1`r`necho MZfixture>target\x86_64-pc-windows-msvc\release\oztapm.exe`r`nexit /b 0`r`n"
    $previousPath = $env:PATH
    $previousBackup = $env:OZTAP_UPDATE_BACKUP
    try {
        $env:PATH = (Join-Path $buildRoot 'tools') + ';' + $env:PATH
        $env:OZTAP_UPDATE_BACKUP = 'backups\existing'
        Assert ((Run-Bat $buildRoot 'make_release.bat --from-update <nul') -eq 0) 'Builder failed'
    } finally {
        $env:PATH = $previousPath
        $env:OZTAP_UPDATE_BACKUP = $previousBackup
    }
    Assert (-not (Get-ChildItem -LiteralPath (Join-Path $buildRoot 'backups') -Filter '*.zip')) 'Duplicate source backup created'
    Assert ((Get-Content -LiteralPath (Join-Path $buildRoot 'release/previous.zip') -Raw) -eq 'KEEP ZIP') 'Previous release lost'
    Assert ((Get-Content -LiteralPath (Join-Path $buildRoot 'release/OZtapM/OZtap DATA/Profiles/private.dat') -Raw) -eq 'KEEP PRIVATE') 'Portable player data lost'
    $builtZip = Get-ChildItem -LiteralPath (Join-Path $buildRoot 'release') -Filter 'OZtapM-win64_*.zip'
    $packed = @(& tar -t -f $builtZip.FullName)
    Assert ($LASTEXITCODE -eq 0) 'Cannot inspect playable ZIP'
    Assert ($packed -contains 'OZtapM/oztapm.exe') 'Playable executable missing'
    Assert (-not ($packed | Where-Object { $_ -match 'OZtap DATA|\.oztapm-version|stage3-01|delete\.mp3' })) 'Private/stale/placeholder files distributed'
    Write-Host 'PASS: builder reuses backup, preserves existing releases/data, packages only game files.'

    # Build the x86 GAME in the same fixture, with the x64 output retained.
    Copy-Item -LiteralPath (Join-Path $updates 'make_release_32bit.bat') -Destination $buildRoot
    Copy-Item -LiteralPath (Join-Path $updates 'tests/fixtures/build.rs') -Destination (Join-Path $buildRoot 'app/build.rs')
    $cargoStub = @'
@echo off
set "FIXTURE_TARGET="
:parse
if "%~1"=="" goto build
if "%~1"=="--target" set "FIXTURE_TARGET=%~2"
shift
goto parse
:build
if not "%FIXTURE_TARGET%"=="i686-pc-windows-msvc" exit /b 73
mkdir "target\%FIXTURE_TARGET%\release" >nul 2>&1
echo MZfixture32>"target\%FIXTURE_TARGET%\release\oztapm.exe"
exit /b 0
'@
    Write-Fixture $buildRoot 'tools/cargo.cmd' $cargoStub
    try {
        $env:PATH = (Join-Path $buildRoot 'tools') + ';' + $env:PATH
        $env:OZTAP_UPDATE_BACKUP = 'backups\existing'
        Assert ((Run-Bat $buildRoot 'make_release_32bit.bat --from-update <nul') -eq 0) '32-bit builder failed'
    } finally {
        $env:PATH = $previousPath
        $env:OZTAP_UPDATE_BACKUP = $previousBackup
    }
    $x86zip = @(Get-ChildItem -LiteralPath (Join-Path $buildRoot 'release') -Filter 'OZtapM-win32_*.zip')
    Assert ($x86zip.Count -eq 1) 'Expected one x86 release'
    $x86packed = @(& tar -t -f $x86zip[0].FullName)
    Assert ($LASTEXITCODE -eq 0) 'Cannot inspect x86 ZIP'
    Assert ($x86packed -contains 'OZtapM/oztapm.exe') 'x86 ZIP root layout incorrect'
    Assert ((Get-Content -LiteralPath (Join-Path $buildRoot 'release/win32/OZtapM/oztapm.exe') -Raw).Trim() -eq 'MZfixture32') 'x86 EXE missing'
    Assert ((Get-Content -LiteralPath (Join-Path $buildRoot 'release/OZtapM/oztapm.exe') -Raw).Trim() -eq 'MZfixture') 'x64 EXE overwritten'
    Assert (Test-Path -LiteralPath $builtZip.FullName) 'x64 ZIP lost'
    Write-Host 'PASS: x86 target selected, separate EXE/folder/ZIP, x64 output retained.'

    foreach ($mode in @('success','failure','empty')) {
        $root = Join-Path $sandbox $mode
        Write-Fixture $root 'app/src/main.rs' 'OLD MAIN'
        Write-Fixture $root 'Cargo.toml' 'workspace'
        Copy-Item -LiteralPath (Join-Path $updates 'apply_update.bat') -Destination $root
        Write-Fixture $root 'updates/make_release.bat' "@echo off`r`nif not `"%~1`"==`"--from-update`" exit /b 31`r`nif not exist `"%OZTAP_UPDATE_BACKUP%/new_files.txt`" exit /b 32`r`necho stub builder received changed-file backup`r`nexit /b 0`r`n"
        if ($mode -eq 'failure') {
            Write-Fixture $root 'updates/make_release.bat' "@echo off`r`nexit /b 1`r`n"
        }
        if ($mode -ne 'empty') {
            Write-Fixture $root 'updates/main.rs' 'NEW MAIN'
            Write-Fixture $root 'updates/updater.rs' 'NEW FILE'
        }
        Write-Fixture $root 'updates/notes.txt' 'KEEP NOTES'
        $code = Run-Bat $root 'apply_update.bat <nul'
        if ($mode -eq 'success') {
            Assert ($code -eq 0) 'Updater success path failed'
            Assert ((Get-Content -LiteralPath (Join-Path $root 'app/src/main.rs') -Raw) -eq 'NEW MAIN') 'Source update missing'
            Assert (Test-Path -LiteralPath (Join-Path $root 'app/src/updater.rs')) 'New file missing'
            Assert (-not (Test-Path -LiteralPath (Join-Path $root 'updates/main.rs'))) 'Applied file not archived'
            $old = @(Get-ChildItem -LiteralPath (Join-Path $root 'backups') -Directory)
            Assert ($old.Count -eq 1) 'Expected one changed-file backup'
            Assert ((Get-Content -LiteralPath (Join-Path $old[0].FullName 'app/main.rs') -Raw) -eq 'OLD MAIN') 'Backup content wrong'
        } elseif ($mode -eq 'failure') {
            Assert ($code -ne 0) 'Failed build reported success'
            Assert ((Get-Content -LiteralPath (Join-Path $root 'app/src/main.rs') -Raw) -eq 'OLD MAIN') 'Rollback did not restore old source'
            Assert (-not (Test-Path -LiteralPath (Join-Path $root 'app/src/updater.rs'))) 'Rollback did not remove new file'
            Assert (Test-Path -LiteralPath (Join-Path $root 'updates/main.rs')) 'Rollback lost staged source'
        } else {
            Assert ($code -ne 0) 'Empty source update was not rejected'
            Assert (-not (Test-Path -LiteralPath (Join-Path $root 'backups'))) 'Empty update created a backup'
        }
        Assert (Test-Path -LiteralPath (Join-Path $root 'updates/make_release.bat')) 'Staged BAT was moved'
        Assert (Test-Path -LiteralPath (Join-Path $root 'updates/notes.txt')) 'Instructions were moved'
        Write-Host "PASS: updater $mode path."
    }
} finally {
    Remove-Item -LiteralPath $sandbox -Recurse -Force
}
