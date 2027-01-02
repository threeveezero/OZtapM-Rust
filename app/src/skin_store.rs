//! Importing user-dropped `.osk` skin archives into OZtapM's own data folder.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use crate::content_safety::{self, PackKind};

pub fn user_skins_dir() -> Option<PathBuf> {
    crate::storage::skins_dir()
}

/// Every installed skin folder, including ones nested inside an archive folder.
pub fn list_skins() -> Vec<PathBuf> {
    let Some(entries) = user_skins_dir().and_then(|root| fs::read_dir(root).ok()) else {
        return Vec::new();
    };
    let mut skins: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| find_skin_root(&entry.path()))
        .collect();
    skins.sort();
    skins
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
    let target = content_safety::new_import_folder(root, name)?;

    let result = (|| -> Result<PathBuf> {
        content_safety::extract_archive(path, &target, PackKind::Skin)?;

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
    find_skin_root_at(directory, 0, &mut 10_000)
}

fn find_skin_root_at(directory: &Path, depth: usize, budget: &mut usize) -> Option<PathBuf> {
    if depth > 16 || *budget == 0 || content_safety::no_links(directory).is_err() { return None; }
    *budget -= 1;
    if content_safety::read_text(&directory.join("skin.ini")).is_ok() {
        return Some(directory.to_path_buf());
    }
    let entries = fs::read_dir(directory).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_skin_root_at(&path, depth + 1, budget) {
                return Some(found);
            }
        }
    }
    None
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
            let mut png = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgba8(1, 1).write_to(&mut png, image::ImageFormat::Png).unwrap();
            archive.write_all(png.get_ref()).unwrap();
            archive.finish().unwrap();
        }

        let folder = import_osk_into(&archive_path, &skins).unwrap();
        assert!(folder.join("skin.ini").is_file());
        assert!(folder.join("menu-background.png").is_file());
        assert!(folder.starts_with(&skins));

        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(skins);
    }

    #[test]
    fn invalid_skin_import_is_removed_without_touching_the_original() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/import-test-temp");
        let root = content_safety::new_import_folder(&base, "bad-skin").unwrap();
        let skins = root.join("skins"); let path = root.join("bad.osk");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("skin.ini", options).unwrap(); archive.write_all(b"[General]\nName: bad\n").unwrap();
        archive.start_file("fake.png", options).unwrap(); archive.write_all(b"MZnot-an-image").unwrap(); archive.finish().unwrap();
        let original = fs::read(&path).unwrap();
        assert!(import_osk_into(&path, &skins).is_err());
        assert_eq!(fs::read_dir(&skins).unwrap().count(), 0);
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_skin_text_and_unused_metadata_do_not_block_safe_assets() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/import-test-temp");
        let root = content_safety::new_import_folder(&base, "legacy-skin").unwrap();
        let skins = root.join("skins");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(1, 1).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let mut encodings = vec![b"[General]\nName: Caf\xe9 skin\n[Mania]\nKeys: 4\n".to_vec()];
        for little in [true, false] {
            let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
            for word in "[General]\nName: 日本語 skin\n[Mania]\nKeys: 4\n".encode_utf16() {
                bytes.extend_from_slice(&if little { word.to_le_bytes() } else { word.to_be_bytes() });
            }
            encodings.push(bytes);
        }
        for (index, ini) in encodings.iter().enumerate() {
            let path = root.join(format!("legacy-{index}.osk"));
            let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            archive.add_directory("./", options).unwrap();
            archive.start_file("./My Skin/skin.ini", options).unwrap(); archive.write_all(ini).unwrap();
            archive.start_file("./My Skin/menu-background.png", options).unwrap(); archive.write_all(png.get_ref()).unwrap();
            archive.start_file("./My Skin/count1s.wav", options).unwrap();
            archive.write_all(b"\xff\xfb\x90\x60legacy MP3 header under WAV name").unwrap();
            archive.start_file("./My Skin/drum-sliderwhistle.wav", options).unwrap();
            // Neither of these optional files is parsed or used by OZtapM.
            archive.start_file("./My Skin/editor-metadata.json", options).unwrap(); archive.write_all(b"{ not OZtapM JSON\x00\xff").unwrap();
            archive.start_file("./My Skin/README.txt", options).unwrap(); archive.write_all(b"legacy notes\xff\x00").unwrap();
            archive.start_file("./My Skin/run.ps1", options).unwrap(); archive.write_all(b"never extract or execute").unwrap();
            archive.start_file("./My Skin/installer.exe", options).unwrap(); archive.write_all(b"MZnever extract").unwrap();
            archive.finish().unwrap();
            let original = fs::read(&path).unwrap();
            let folder = import_osk_into(&path, &skins).unwrap();
            let text = content_safety::read_text(&folder.join("skin.ini")).unwrap();
            assert!(text.contains(if index == 0 { "Café" } else { "日本語" }));
            assert!(folder.join("menu-background.png").is_file());
            assert!(folder.join("count1s.wav").is_file());
            assert!(!folder.join("drum-sliderwhistle.wav").exists());
            for extra in ["editor-metadata.json", "README.txt", "run.ps1", "installer.exe"] {
                assert!(!folder.join(extra).exists(), "unused or executable extra extracted: {extra}");
            }
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn consumed_skin_data_still_fails_closed_and_preserves_original() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/import-test-temp");
        let root = content_safety::new_import_folder(&base, "unsafe-skin").unwrap();
        let skins = root.join("skins");
        for (index, (name, bytes)) in [
            ("menu-background.png", b"MZexecutable".as_slice()),
            ("menuback.wav", b"MZexecutable".as_slice()),
            ("MainHUDComponents.json", b"[[[[ incomplete".as_slice()),
            ("skin.ini", b"[General]\nName: binary\0text".as_slice()),
            ("../escaped.ps1", b"do not write".as_slice()),
            ("./../escaped.ps1", b"do not write".as_slice()),
        ].iter().enumerate() {
            let path = root.join(format!("bad-{index}.osk"));
            let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            if *name != "skin.ini" {
                archive.start_file("skin.ini", options).unwrap();
                archive.write_all(b"[General]\nName: bad\n[Mania]\nKeys: 4\n").unwrap();
            }
            archive.start_file(*name, options).unwrap(); archive.write_all(bytes).unwrap(); archive.finish().unwrap();
            let original = fs::read(&path).unwrap();
            assert!(import_osk_into(&path, &skins).is_err(), "{name}");
            assert_eq!(fs::read(&path).unwrap(), original);
            assert_eq!(fs::read_dir(&skins).unwrap().count(), 0);
            assert!(!root.join("escaped.ps1").exists());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn complete_bundled_skin_round_trips_through_the_actual_archive_importer() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/import-test-temp");
        let root = content_safety::new_import_folder(&base, "full-skin").unwrap();
        let path = root.join("foxy2920.osk");
        fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(directory).unwrap().flatten() {
                if entry.path().is_dir() { collect(&entry.path(), files); }
                else { files.push(entry.path()); }
            }
        }
        let mut files = Vec::new(); collect(&source, &mut files); files.sort();
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for file in files {
            let name = file.strip_prefix(&source).unwrap().to_string_lossy().replace('\\', "/");
            archive.start_file(format!("Skin/{name}"), options).unwrap();
            archive.write_all(&fs::read(file).unwrap()).unwrap();
        }
        archive.finish().unwrap();
        let folder = import_osk_into(&path, &root.join("skins")).unwrap();
        for keys in [4, 7] {
            crate::skin::Skin::load(&folder, keys).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }
}
