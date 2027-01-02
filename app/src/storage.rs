//! Writable OZtapM data locations.
//!
//! Prefer `OZtap DATA` beside the EXE. Settings/imports can fall back when that
//! is read-only; profiles/replays deliberately stay beside the EXE or do not
//! persist. Never save scores/replays into an external osu! Songs directory.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();

fn resolve_data_root() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    // Preferred: a visible folder beside the game.
    if let Ok(executable) = env::current_exe() {
        if let Some(parent) = executable.parent() {
            candidates.push(parent.join("OZtap DATA"));
        }
    }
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
    data_root().map(|root| root.join("Songs"))
}

pub fn skins_dir() -> Option<PathBuf> {
    data_root().map(|root| root.join("Skins"))
}

pub fn profiles_dir() -> Option<PathBuf> {
    portable_profiles_dir(&env::current_exe().ok()?)
}

fn portable_profiles_dir(executable: &Path) -> Option<PathBuf> {
    let root = executable.parent()?.join("OZtap DATA");
    if root.exists() && crate::content_safety::no_links(&root).is_err() { return None; }
    if !ensure_writable(&root) || crate::content_safety::no_links(&root).is_err() { return None; }
    let profiles = root.join("Profiles");
    if profiles.exists() && crate::content_safety::no_links(&profiles).is_err() { return None; }
    Some(profiles)
}

/// Copy everything under `from` that `to` does not have yet.
fn copy_missing(from: &Path, to: &Path) {
    let Ok(entries) = fs::read_dir(from) else {
        return;
    };
    if let Err(error) = fs::create_dir_all(to) {
        eprintln!("cannot create {}: {error}", to.display());
        return;
    }
    for entry in entries.flatten() {
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_missing(&source, &target);
        } else if !target.exists() {
            if let Err(error) = fs::copy(&source, &target) {
                eprintln!("cannot copy {}: {error}", source.display());
            }
        }
    }
}

/// Fill the data folder: bring over data from the old location, then copy the
/// bundled songs and skin so everything is in one place.
pub fn prepare(bundled_maps: Option<PathBuf>, bundled_skin: Option<PathBuf>) {
    let Some(root) = data_root() else {
        return;
    };
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let old = PathBuf::from(local).join("OZtapM");
        if old != root && !root.join("settings.ini").exists() && old.is_dir() {
            copy_missing(&old.join("maps"), &root.join("Songs"));
            copy_missing(&old.join("skins"), &root.join("Skins"));
            let _ = fs::copy(old.join("settings.ini"), root.join("settings.ini"));
        }
    }
    let _ = fs::create_dir_all(root.join("Songs"));
    let _ = fs::create_dir_all(root.join("Skins"));
    if let Some(maps) = bundled_maps {
        copy_missing(&maps, &root.join("Songs"));
    }
    if let Some(skin) = bundled_skin {
        if let Some(name) = skin.file_name() {
            copy_missing(&skin, &root.join("Skins").join(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_storage_is_beside_the_executable_or_unavailable_not_redirected() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/portable-profile-tests")
            .join(format!("{}-{}", std::process::id(), std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&root).unwrap();
        assert_eq!(portable_profiles_dir(&root.join("oztapm.exe")), Some(root.join("OZtap DATA/Profiles")));
        let blocked = root.join("blocked"); fs::create_dir(&blocked).unwrap();
        fs::write(blocked.join("OZtap DATA"), b"existing file must survive").unwrap();
        assert_eq!(portable_profiles_dir(&blocked.join("oztapm.exe")), None);
        assert_eq!(fs::read(blocked.join("OZtap DATA")).unwrap(), b"existing file must survive");
        fs::remove_dir_all(root).unwrap();
    }
}
