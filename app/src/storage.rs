//! Writable OZtapM data locations.
//!
//! The normal location is `%LOCALAPPDATA%\OZtapM`. Some environments
//! (sandboxes, locked-down profiles, or a roamed distribution) deny writes
//! there, so the client probes writable candidates once and falls back to a
//! portable folder next to `oztapm.exe`, then the current directory, then the
//! temp directory. Every component uses the same resolved root so settings,
//! imported maps, and imported skins stay together.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();

fn resolve_data_root() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(local) = env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("OZtapM"));
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        candidates.push(PathBuf::from(appdata).join("OZtapM"));
    }
    if let Ok(executable) = env::current_exe() {
        if let Some(parent) = executable.parent() {
            candidates.push(parent.join("oztapm-data"));
        }
    }
    if let Ok(current) = env::current_dir() {
        candidates.push(current.join("oztapm-data"));
    }
    candidates.push(env::temp_dir().join("OZtapM"));
    candidates.dedup();

    for candidate in candidates {
        if ensure_writable(&candidate) {
            return Some(candidate);
        }
    }
    eprintln!("could not find a writable OZtapM data directory");
    None
}

fn ensure_writable(directory: &Path) -> bool {
    if fs::create_dir_all(directory).is_err() {
        return false;
    }
    let probe = directory.join(format!(".write-test-{}", std::process::id()));
    let ok = fs::write(&probe, b"ok").is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

pub fn data_root() -> Option<&'static Path> {
    DATA_ROOT
        .get_or_init(resolve_data_root)
        .as_deref()
}

pub fn settings_file() -> Option<PathBuf> {
    data_root().map(|root| root.join("settings.ini"))
}

pub fn maps_dir() -> Option<PathBuf> {
    data_root().map(|root| root.join("maps"))
}

pub fn skins_dir() -> Option<PathBuf> {
    data_root().map(|root| root.join("skins"))
}
