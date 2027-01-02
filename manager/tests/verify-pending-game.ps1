# Test an isolated source copy with pending Rust files overlaid. Never Apply,
# build a distributable, run the game, or touch the release/portable EXEs.
param([switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
$project = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$fixture = Join-Path $PSScriptRoot ('.pending-game-' + [guid]::NewGuid().ToString('N'))
$previousTarget = $env:CARGO_TARGET_DIR
New-Item -ItemType Directory -Path "$fixture\app" -Force | Out-Null
try {
    Copy-Item "$project\Cargo.toml", "$project\Cargo.lock" -Destination $fixture
    Copy-Item "$project\src" -Destination $fixture -Recurse
    Copy-Item "$project\app\Cargo.toml", "$project\app\build.rs", "$project\app\app.rc" -Destination "$fixture\app"
    Copy-Item "$project\app\src", "$project\app\assets" -Destination "$fixture\app" -Recurse
    # These app-source update sets may already be partly/all applied. Overlay
    # only the files actually pending; do not resurrect old changes in updates/.
    $allowed = @('main.rs', 'library.rs', 'library_source.rs', 'profiles.rs', 'storage.rs', 'audio.rs', 'ui.rs', 'menu_back.rs', 'content_safety.rs', 'skin_store.rs', 'song_select.rs', 'song_select_ui.rs', 'scene.rs', 'renderer.rs', 'button_art.rs', 'menu_music.rs')
    $pending = @(Get-ChildItem -LiteralPath "$project\updates" -File -Filter '*.rs')
    if ($pending.Count -eq 0) { throw 'No pending app-source Rust files to verify' }
    foreach ($file in $pending) {
        if ($file.Name -notin $allowed) { throw "Unsupported pending app-source file: $($file.Name)" }
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path "$fixture\app\src" $file.Name)
    }
    # Copy-Item preserves timestamps. Force this test crate to rebuild on each
    # disposable path: a cached executable embeds the previous fixture's
    # CARGO_MANIFEST_DIR, whose assets were correctly removed after that run.
    (Get-Item -LiteralPath "$fixture\app\src\main.rs").LastWriteTimeUtc = [DateTime]::UtcNow
    $env:CARGO_TARGET_DIR = "$project\target"
    if ($CheckOnly) {
        & cargo check --offline --locked --manifest-path "$fixture\Cargo.toml" -p oztapm-app --tests
    } else {
        New-Item -ItemType Directory -Path "$fixture\assets" -Force | Out-Null
        Copy-Item "$project\assets\maps" -Destination "$fixture\assets" -Recurse
        Copy-Item "$project\skins" -Destination $fixture -Recurse
        & cargo test --offline --locked --manifest-path "$fixture\Cargo.toml" -p oztapm-app -- --test-threads=1
    }
    if ($LASTEXITCODE -ne 0) { throw 'Pending game checks failed' }
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    # Only the uniquely named disposable test fixture this invocation created.
    Remove-Item -LiteralPath $fixture -Recurse -Force
}
