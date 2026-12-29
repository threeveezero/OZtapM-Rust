//! Importing user-dropped `.osk` skin archives into OZtapM's own data folder.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use zip::ZipArchive;

pub fn user_skins_dir() -> Option<PathBuf> {
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(local).join("OZtapM").join("skins"));
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("OZtapM").join("skins"));
    }
    env::current_exe()
        .ok()?
        .parent()
        .map(|parent| parent.join("oztapm-skins"))
}

pub fn import_osk(path: &Path) -> Result<PathBuf> {
    let root =
        user_skins_dir().ok_or_else(|| anyhow!("no writable OZtapM skins directory"))?;
    import_osk_into(path, &root)
}

fn import_osk_into(path: &Path, root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root)
        .with_context(|| format!("create skins directory {}", root.display()))?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("imported-skin");
    let target = unique_directory(&root, name)?;

    let result = (|| -> Result<PathBuf> {
        let file = fs::File::open(path)
            .with_context(|| format!("open dropped skin archive {}", path.display()))?;
        let mut archive = ZipArchive::new(file)
            .with_context(|| format!("read dropped skin archive {}", path.display()))?;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .with_context(|| format!("read skin archive entry {index}"))?;
            let Some(relative) = entry.enclosed_name().map(|name| name.to_path_buf()) else {
                continue;
            };
            if relative.components().count() == 0 {
                continue;
            }
            let output = target.join(&relative);
            if entry.is_dir() {
                fs::create_dir_all(&output)?;
                continue;
            }
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut destination = fs::File::create(&output)
                .with_context(|| format!("extract dropped skin entry {}", output.display()))?;
            io::copy(&mut entry, &mut destination)?;
        }

        let skin_root = find_skin_root(&target)
            .ok_or_else(|| anyhow!("{} contains no skin.ini", path.display()))?;
        Ok(skin_root)
    })();

    match result {
        Ok(skin_root) => Ok(skin_root),
        Err(error) => {
            let _ = fs::remove_dir_all(&target);
            Err(error)
        }
    }
}

fn find_skin_root(directory: &Path) -> Option<PathBuf> {
    if directory.join("skin.ini").is_file() {
        return Some(directory.to_path_buf());
    }
    let entries = fs::read_dir(directory).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_skin_root(&path) {
                return Some(found);
            }
        }
    }
    None
}

fn unique_directory(root: &Path, name: &str) -> Result<PathBuf> {
    let base: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric()
                || character == ' '
                || character == '-'
                || character == '_'
                || character == '.'
            {
                character
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect();
    let base = if base.is_empty() {
        "imported-skin".to_owned()
    } else {
        base
    };

    for suffix in 1..=999 {
        let candidate = if suffix == 1 {
            root.join(&base)
        } else {
            root.join(format!("{base} ({suffix})"))
        };
        if !candidate.exists() {
            fs::create_dir(&candidate)
                .with_context(|| format!("create skin directory {}", candidate.display()))?;
            return Ok(candidate);
        }
    }
    Err(anyhow!("could not find a free skin directory for {name:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn imports_an_osk_into_the_private_skins_directory() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("target")
            .join("import-test-temp");
        let source = base.join(format!("osk-source-{}", std::process::id()));
        let skins = base.join(format!("osk-skins-{}", std::process::id()));
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&skins);
        fs::create_dir_all(&source).unwrap();

        let archive_path = source.join("My Test Skin.osk");
        {
            let file = fs::File::create(&archive_path).unwrap();
            let mut archive = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            archive.start_file("skin.ini", options).unwrap();
            archive
                .write_all(b"[General]\nName: My Test Skin\n\n[Mania]\nKeys: 4\n")
                .unwrap();
            archive.start_file("menu-background.png", options).unwrap();
            archive.write_all(b"placeholder").unwrap();
            archive.finish().unwrap();
        }

        let folder = import_osk_into(&archive_path, &skins).unwrap();
        assert!(folder.join("skin.ini").is_file());
        assert!(folder.join("menu-background.png").is_file());
        assert!(folder.starts_with(&skins));

        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(skins);
    }
}
