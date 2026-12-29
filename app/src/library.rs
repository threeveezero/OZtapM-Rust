//! Song library.
//!
//! The library contains the map packs shipped in `assets/maps` plus maps the
//! user explicitly dragged into OZtapM. It deliberately never scans or reads
//! the user's osu! installation or song library.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use zip::ZipArchive;

#[derive(Clone, Debug)]
pub struct SongDifficulty {
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub version: String,
    pub keys: usize,
    pub overall_difficulty: f64,
    pub bpm: Option<f64>,
    pub length_ms: u64,
    pub object_count: usize,
    pub osu_path: PathBuf,
    pub background_path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct SongPack {
    pub title: String,
    pub artist: String,
    pub difficulties: Vec<SongDifficulty>,
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub packs: Vec<SongPack>,
}

impl Library {
    #[allow(dead_code)]
    pub fn load_bundled() -> Self {
        let mut library = Self::default();
        if let Some(root) = bundled_maps_dir() {
            library.scan_root(&root);
        }
        library
    }

    pub fn load_all() -> Self {
        let mut library = Self::default();
        if let Some(root) = bundled_maps_dir() {
            library.scan_root(&root);
        }
        if let Some(root) = user_maps_dir() {
            library.scan_root(&root);
        }
        library
    }

    fn scan_root(&mut self, root: &Path) {
        let mut directories = Vec::new();
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    directories.push(entry.path());
                }
            }
        }
        directories.sort();

        for directory in directories {
            let mut files = Vec::new();
            collect_osu_files(&directory, &mut files);
            files.sort();

            let mut difficulties: Vec<SongDifficulty> = files
                .into_iter()
                .filter_map(|path| scan_osu_metadata(&path))
                .collect();
            // Keep placeholder "Delete" charts at the end so a pack opens on
            // a real difficulty instead of a mostly empty chart.
            difficulties.sort_by(|left, right| {
                let left_deleted = left.version.to_ascii_lowercase().contains("delete");
                let right_deleted = right.version.to_ascii_lowercase().contains("delete");
                left_deleted
                    .cmp(&right_deleted)
                    .then_with(|| left.version.cmp(&right.version))
            });
            let Some(first) = difficulties.first() else {
                continue;
            };

            self.packs.push(SongPack {
                title: first.title.clone(),
                artist: first.artist.clone(),
                difficulties,
            });
        }
    }

    pub fn difficulty(&self, pack: usize, difficulty: usize) -> Option<&SongDifficulty> {
        self.packs.get(pack)?.difficulties.get(difficulty)
    }

    pub fn first_difficulty(&self) -> Option<&SongDifficulty> {
        self.packs
            .first()
            .and_then(|pack| pack.difficulties.first())
    }

    pub fn pack_index_for_folder(&self, folder: &Path) -> Option<usize> {
        self.packs.iter().position(|pack| {
            pack.difficulties
                .iter()
                .any(|difficulty| difficulty.osu_path.starts_with(folder))
        })
    }
}

pub fn user_maps_dir() -> Option<PathBuf> {
    crate::storage::maps_dir()
}

fn collect_osu_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_osu_files(&path, files);
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("osu"))
        {
            files.push(path);
        }
    }
}

/// Import an .osz or .osu the user explicitly dropped into the client. The
/// import lives under OZtapM's own local data directory; the user's osu!
/// library is never modified or scanned.
pub fn import_map_file(path: &Path) -> Result<PathBuf> {
    let root =
        user_maps_dir().ok_or_else(|| anyhow!("no writable OZtapM maps directory"))?;
    import_map_file_into(path, &root)
}

fn import_map_file_into(path: &Path, root: &Path) -> Result<PathBuf> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "osz" => import_osz(path, root),
        "osu" => import_osu(path, root),
        _ => Err(anyhow!(
            "only .osz beatmap archives and .osu files can be imported"
        )),
    }
}

fn import_osz(path: &Path, root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root)
        .with_context(|| format!("create maps directory {}", root.display()))?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("imported-map");
    let target = unique_directory(&root, name)?;

    let result = (|| -> Result<()> {
        let file = fs::File::open(path)
            .with_context(|| format!("open dropped archive {}", path.display()))?;
        let mut archive = ZipArchive::new(file)
            .with_context(|| format!("read dropped archive {}", path.display()))?;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .with_context(|| format!("read archive entry {index}"))?;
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
                .with_context(|| format!("extract dropped map entry {}", output.display()))?;
            io::copy(&mut entry, &mut destination)?;
        }

        shorten_long_osu_names(&target)?;
        let mut maps = Vec::new();
        collect_osu_files(&target, &mut maps);
        if maps.is_empty() {
            return Err(anyhow!("{} contains no .osu file", path.display()));
        }
        Ok(())
    })();

    if let Err(error) = result {
        let _ = fs::remove_dir_all(&target);
        return Err(error);
    }
    Ok(target)
}

fn import_osu(path: &Path, root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root)
        .with_context(|| format!("create maps directory {}", root.display()))?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("imported-map");
    let target = unique_directory(&root, name)?;

    let result = (|| -> Result<()> {
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow!("dropped .osu has no file name"))?;
        let target_name = if file_name.to_string_lossy().chars().count() > 80 {
            std::ffi::OsStr::new("map.osu")
        } else {
            file_name
        };
        fs::copy(path, target.join(target_name))
            .with_context(|| format!("copy dropped .osu {}", path.display()))?;

        let text = fs::read_to_string(path)
            .with_context(|| format!("read dropped .osu {}", path.display()))?;
        let (audio_file, background_file) = parse_asset_names(&text);
        let source_dir = path.parent().unwrap_or_else(|| Path::new("."));
        copy_referenced_asset(source_dir, &target, audio_file.as_deref());
        copy_referenced_asset(source_dir, &target, background_file.as_deref());
        Ok(())
    })();

    if let Err(error) = result {
        let _ = fs::remove_dir_all(&target);
        return Err(error);
    }
    Ok(target)
}

/// Long `.osu` filenames (often the full `Artist - Title [Difficulty].osu`
/// form) can exceed Windows' path limit once the pack is extracted into the
/// data folder. Difficulty names come from the file contents, not the filename,
/// so shorten only the filename.
fn shorten_long_osu_names(root: &Path) -> Result<()> {
    let mut maps = Vec::new();
    collect_osu_files(root, &mut maps);
    for (index, path) in maps.into_iter().enumerate() {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.chars().count() <= 80 {
            continue;
        }
        let Some(parent) = path.parent() else {
            continue;
        };
        for suffix in 1..=999 {
            let candidate_name = if suffix == 1 {
                format!("map-{:02}.osu", index + 1)
            } else {
                format!("map-{:02}-{suffix}.osu", index + 1)
            };
            let candidate = parent.join(candidate_name);
            if candidate.exists() {
                continue;
            }
            fs::rename(&path, &candidate)
                .with_context(|| format!("shorten imported map filename {}", path.display()))?;
            break;
        }
    }
    Ok(())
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
        "imported-map".to_owned()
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
                .with_context(|| format!("create import directory {}", candidate.display()))?;
            return Ok(candidate);
        }
    }
    Err(anyhow!("could not find a free import directory for {name:?}"))
}

fn parse_asset_names(text: &str) -> (Option<String>, Option<String>) {
    let mut section = String::new();
    let mut audio_file = None;
    let mut background_file = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_ascii_lowercase();
            continue;
        }
        if section == "general" {
            if let Some(value) = line.strip_prefix("AudioFilename:") {
                let value = value.trim();
                if !value.is_empty() {
                    audio_file = Some(value.to_owned());
                }
            }
        } else if section == "events" && line.starts_with("0,0,") {
            if let Some(start) = line.find('"') {
                if let Some(end) = line[start + 1..].find('"') {
                    background_file = Some(line[start + 1..start + 1 + end].to_owned());
                }
            }
        }
    }
    (audio_file, background_file)
}

fn copy_referenced_asset(source_dir: &Path, target: &Path, name: Option<&str>) {
    let Some(name) = name else {
        return;
    };
    let normalized = name.trim().replace('\\', "/");
    let relative = Path::new(&normalized);
    if normalized.is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return;
    }
    let source = source_dir.join(relative);
    if !source.is_file() {
        return;
    }
    let destination = target.join(relative);
    if let Some(parent) = destination.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(error) = fs::copy(&source, &destination) {
        eprintln!(
            "could not copy imported map asset {}: {error}",
            source.display()
        );
    }
}

pub fn bundled_maps_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(executable) = env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join("assets").join("maps"));
        }
    }

    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("assets")
            .join("maps"),
    );

    if let Ok(directory) = env::current_dir() {
        candidates.push(directory.join("assets").join("maps"));
    }

    candidates.into_iter().find(|directory| directory.is_dir())
}

fn scan_osu_metadata(path: &Path) -> Option<SongDifficulty> {
    let text = fs::read_to_string(path).ok()?;
    let mut section = String::new();
    let mut title = String::new();
    let mut artist = String::new();
    let mut creator = String::new();
    let mut version = String::new();
    let mut keys = 0usize;
    let mut overall_difficulty = 0.0;
    let mut bpm = None;
    let mut length_ms = 0u64;
    let mut object_count = 0usize;
    let mut background_file = String::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_ascii_lowercase();
            continue;
        }

        if section == "metadata" {
            if let Some(value) = line.strip_prefix("Title:") {
                title = value.trim().to_owned();
            } else if let Some(value) = line.strip_prefix("Artist:") {
                artist = value.trim().to_owned();
            } else if let Some(value) = line.strip_prefix("Creator:") {
                creator = value.trim().to_owned();
            } else if let Some(value) = line.strip_prefix("Version:") {
                version = value.trim().to_owned();
            }
        } else if section == "difficulty" {
            if let Some(value) = line.strip_prefix("CircleSize:") {
                keys = value.trim().parse::<usize>().unwrap_or(0);
            } else if let Some(value) = line.strip_prefix("OverallDifficulty:") {
                overall_difficulty = value.trim().parse::<f64>().unwrap_or(0.0);
            }
        } else if section == "timingpoints" && bpm.is_none() {
            let mut fields = line.split(',');
            let _time = fields.next();
            if let Some(beat_length) = fields.next().and_then(|value| value.trim().parse::<f64>().ok()) {
                if beat_length > 0.0 {
                    bpm = Some(60_000.0 / beat_length);
                }
            }
        } else if section == "hitobjects" {
            object_count += 1;
            let mut fields = line.split(',');
            let _x = fields.next();
            let _y = fields.next();
            let start = fields
                .next()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let kind = fields
                .next()
                .and_then(|value| value.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let mut end = start;
            let object_params = fields.nth(1);
            if kind & 128 != 0 {
                if let Some(params) = object_params {
                    if let Some(value) = params.split(':').next() {
                        end = value.trim().parse::<u64>().unwrap_or(start);
                    }
                }
            } else if kind & 8 != 0 {
                if let Some(value) = object_params {
                    end = value.trim().parse::<u64>().unwrap_or(start);
                }
            }
            length_ms = length_ms.max(end);
        } else if section == "events" && line.starts_with("0,0,") {
            if let Some(start) = line.find('"') {
                if let Some(end) = line[start + 1..].find('"') {
                    background_file = line[start + 1..start + 1 + end].to_owned();
                }
            }
        }
    }

    if keys == 0 || title.is_empty() {
        return None;
    }

    let directory = path.parent()?;
    let background_path = (!background_file.is_empty())
        .then(|| directory.join(&background_file))
        .filter(|candidate| candidate.is_file());

    Some(SongDifficulty {
        title,
        artist,
        creator,
        version,
        keys,
        overall_difficulty,
        bpm,
        length_ms,
        object_count,
        osu_path: path.to_path_buf(),
        background_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_the_bundled_map_packs() {
        let library = Library::load_bundled();
        assert_eq!(library.packs.len(), 5, "{:?}", library.packs);
        let stage3 = library
            .packs
            .iter()
            .find(|pack| pack.title.contains("Stage 3"))
            .expect("Stage 3 pack");
        assert_eq!(stage3.difficulties.len(), 17);
        assert!(!stage3
            .difficulties
            .first()
            .unwrap()
            .version
            .to_ascii_lowercase()
            .contains("delete"));
        assert!(library
            .packs
            .iter()
            .flat_map(|pack| pack.difficulties.iter())
            .any(|difficulty| difficulty.keys == 7));
        assert!(library
            .packs
            .iter()
            .flat_map(|pack| pack.difficulties.iter())
            .any(|difficulty| difficulty.keys == 4));
        assert!(library
            .packs
            .iter()
            .flat_map(|pack| pack.difficulties.iter())
            .filter(|difficulty| !difficulty.version.to_ascii_lowercase().contains("delete"))
            .all(|difficulty| difficulty.background_path.is_some()));
    }

    fn temp_import_dir(tag: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("target")
            .join("import-test-temp")
            .join(format!("{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    const MINIMAL_OSU: &str = "osu file format v14\n\n[General]\nAudioFilename: audio.mp3\n\n[Metadata]\nTitle: Imported Test\nArtist: Test Artist\nVersion: Normal\n\n[Difficulty]\nCircleSize: 4\n\n[Events]\n0,0,\"bg.jpg\",0,0\n";

    #[test]
    fn imports_a_standalone_osu_with_its_assets() {
        let source = temp_import_dir("osu-source");
        let maps = temp_import_dir("osu-maps");
        fs::write(source.join("song.osu"), MINIMAL_OSU).unwrap();
        fs::write(source.join("audio.mp3"), b"audio").unwrap();
        fs::write(source.join("bg.jpg"), b"background").unwrap();

        let folder = import_map_file_into(&source.join("song.osu"), &maps).unwrap();
        assert!(folder.join("song.osu").is_file());
        assert!(folder.join("audio.mp3").is_file());
        assert!(folder.join("bg.jpg").is_file());

        let mut library = Library::default();
        library.scan_root(&maps);
        assert_eq!(library.packs.len(), 1);
        assert_eq!(library.packs[0].difficulties[0].keys, 4);
        assert!(library.packs[0].difficulties[0].background_path.is_some());

        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(maps);
    }

    #[test]
    fn imports_an_osz_archive() {
        use std::io::Write;

        let source = temp_import_dir("osz-source");
        let maps = temp_import_dir("osz-maps");
        let archive_path = source.join("pack.osz");
        {
            let file = fs::File::create(&archive_path).unwrap();
            let mut archive = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let long_name = format!(
                "{} - Imported Test [Very Long Difficulty Name].osu",
                "A".repeat(60)
            );
            archive.start_file(long_name, options).unwrap();
            archive.write_all(MINIMAL_OSU.as_bytes()).unwrap();
            archive.start_file("audio.mp3", options).unwrap();
            archive.write_all(b"audio").unwrap();
            archive.finish().unwrap();
        }

        let folder = import_map_file_into(&archive_path, &maps).unwrap();
        assert!(folder.join("map-01.osu").is_file());
        assert!(folder.join("audio.mp3").is_file());

        let mut library = Library::default();
        library.scan_root(&maps);
        assert_eq!(library.packs.len(), 1);
        assert_eq!(library.packs[0].title, "Imported Test");

        let _ = fs::remove_dir_all(source);
        let _ = fs::remove_dir_all(maps);
    }
}
