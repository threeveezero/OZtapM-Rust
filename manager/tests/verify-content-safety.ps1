param([switch]$AllTests)
$ErrorActionPreference = 'Stop'
$project = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$fixture = Join-Path $PSScriptRoot ('.content-safety-' + [guid]::NewGuid().ToString('N'))
$previousTarget = $env:CARGO_TARGET_DIR
New-Item -ItemType Directory -Path "$fixture\app" -Force | Out-Null
try {
    Copy-Item "$project\Cargo.toml", "$project\Cargo.lock" -Destination $fixture
    Copy-Item "$project\src" -Destination $fixture -Recurse
    Copy-Item "$project\app\Cargo.toml" -Destination "$fixture\app"
    Copy-Item "$project\app\build.rs" -Destination "$fixture\app\build.rs"
    Copy-Item "$project\app\src", "$project\app\assets" -Destination "$fixture\app" -Recurse
    foreach ($name in @('content_safety.rs', 'content_import.rs', 'main.rs', 'library.rs', 'skin_store.rs', 'skin.rs', 'ui.rs', 'results.rs', 'audio.rs')) {
        Copy-Item "$project\app\src\$name" -Destination "$fixture\app\src\$name"
    }
    if ($AllTests) {
        New-Item -ItemType Directory -Path "$fixture\assets" -Force | Out-Null
        Copy-Item "$project\assets\maps" -Destination "$fixture\assets" -Recurse
        Copy-Item "$project\skins" -Destination $fixture -Recurse
    }
    $env:CARGO_TARGET_DIR = "$project\target"
    $filters = if ($AllTests) { @('') } else { @('content_safety::', 'content_import::', 'library::tests::imports_', 'skin_store::tests::', 'skin::tests::rejects_') }
    foreach ($filter in $filters) {
        & cargo test --offline --locked --manifest-path "$fixture\Cargo.toml" -p oztapm-app $filter -- --test-threads=1
        if ($LASTEXITCODE -ne 0) { throw "Cargo tests failed ($filter)" }
    }
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    # Only this script's uniquely named disposable fixture is removed.
    Remove-Item -LiteralPath $fixture -Recurse -Force
}
