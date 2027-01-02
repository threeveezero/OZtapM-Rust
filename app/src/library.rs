//! Song library.
//!
//! Bundled/imported songs plus an explicitly opted-in, read-only osu! Songs
//! source. External charts/media are referenced in place, never imported.

use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;
use oztapm_engine::mania_star::star_rating;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use crate::content_safety::{self, PackKind};

#[derive(Clone, Debug)]
pub struct SongDifficulty {
    pub map_id: String,
    pub legacy_map_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub version: String,
    pub keys: usize,
    pub overall_difficulty: f64,
    pub hp: f64,
    /// External indexing defers full decoding/rating until the chart is played.
    pub stars: Option<f64>,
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
        let user = user_maps_dir();
        if let Some(root) = &user {
            library.scan_root(root);
        }
        // Bundled packs are copied into Songs; load any that could not be.
        if let Some(entries) = bundled_maps_dir().and_then(|root| fs::read_dir(root).ok()) {
            let mut missing: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_dir()
                        && !user.as_ref().zip(path.file_name())
                            .is_some_and(|(root, name)| root.join(name).is_dir())
                })
                .collect();
            missing.sort();
            for directory in missing {
                library.scan_folder(&directory);
            }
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
            self.scan_folder(&directory);
        }
    }

    fn scan_folder(&mut self, directory: &Path) {
            let mut files = Vec::new();
            collect_osu_files(directory, &mut files);
            files.sort();

            let mut difficulties: Vec<SongDifficulty> = files
                .into_iter()
                .filter_map(|path| scan_osu_metadata(&path, false))
                .collect();
            // Keep placeholder "Delete" charts at the end so a pack opens on
            // a real difficulty instead of a mostly empty chart.
            difficulties.sort_by(|left, right| {
                let left_deleted = left.version.to_ascii_lowercase().contains("delete");
                let right_deleted = right.version.to_ascii_lowercase().contains("delete");
                left_deleted
                    .cmp(&right_deleted)
                    .then_with(|| dan_rank(&left.version).cmp(&dan_rank(&right.version)))
                    .then_with(|| left.version.cmp(&right.version))
            });
            let Some(first) = difficulties.first() else {
                return;
            };

            self.packs.push(SongPack {
                title: first.title.clone(),
                artist: first.artist.clone(),
                difficulties,
            });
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

    /// Local copies win; do not display the same chart again from osu!.
    pub fn with_external(&self, external: &Library) -> Self {
        let mut result = self.clone();
        let mut seen: std::collections::HashSet<String> = self.packs.iter()
            .flat_map(|pack| &pack.difficulties).map(|map| map.map_id.clone()).collect();
        for pack in &external.packs {
            let difficulties: Vec<_> = pack.difficulties.iter()
                .filter(|map| seen.insert(map.map_id.clone())).cloned().collect();
            if !difficulties.is_empty() {
                result.packs.push(SongPack { title: pack.title.clone(), artist: pack.artist.clone(), difficulties });
            }
        }
        result
    }
}

pub fn user_maps_dir() -> Option<PathBuf> {
    crate::storage::maps_dir()
}

fn collect_osu_files(directory: &Path, files: &mut Vec<PathBuf>) {
    collect_osu_files_at(directory, files, 0, &mut 10_000);
}

fn collect_osu_files_at(directory: &Path, files: &mut Vec<PathBuf>, depth: usize, budget: &mut usize) {
    if depth > 16 || *budget == 0 || content_safety::no_links(directory).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if *budget == 0 { break; }
        *budget -= 1;
        let path = entry.path();
        if content_safety::no_links(&path).is_err() { continue; }
        if path.is_dir() {
            collect_osu_files_at(&path, files, depth + 1, budget);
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
/// library is never modified by importing. External scanning is separate.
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
    let target = content_safety::new_import_folder(root, name)?;

    let result = (|| -> Result<()> {
        content_safety::extract_archive(path, &target, PackKind::Map)?;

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
    let target = content_safety::new_import_folder(root, name)?;

    let result = (|| -> Result<()> {
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow!("dropped .osu has no file name"))?;
        let target_name = if file_name.to_string_lossy().chars().count() > 80 {
            std::ffi::OsStr::new("map.osu")
        } else {
            file_name
        };
        let text = content_safety::read_text(path)?;
        fs::write(target.join(target_name), &text)?;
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
    let Some(source) = content_safety::asset_path(source_dir, name) else { return; };
    if content_safety::validate_file(&source).is_err() { return; }
    let Ok(relative) = content_safety::relative_path(name.trim()) else { return; };
    let destination = target.join(relative);
    if let Some(parent) = destination.parent() {
        if fs::create_dir_all(parent).is_err() || content_safety::no_links(parent).is_err() { return; }
    }
    // Bound the actual copy, not just the size checked before opening it.
    if let Ok(mut input) = content_safety::open_file(&source, 256 * 1024 * 1024) {
        use std::io::Read;
        if let Ok(mut output) = fs::OpenOptions::new().write(true).create_new(true).open(&destination) {
            let result = std::io::copy(&mut (&mut input).take(256 * 1024 * 1024 + 1), &mut output);
            drop(output);
            if result.is_err() || result.is_ok_and(|n| n > 256 * 1024 * 1024)
                || content_safety::validate_file(&destination).is_err() {
                let _ = fs::remove_file(destination);
            }
        }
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

pub(crate) enum MetadataScan {
    Chart(SongDifficulty),
    OtherMode,
    Invalid,
}

pub(crate) fn scan_osu_metadata(path: &Path, mania_only: bool) -> Option<SongDifficulty> {
    match scan_chart_metadata(path, mania_only) {
        MetadataScan::Chart(chart) => Some(chart),
        _ => None,
    }
}

pub(crate) fn scan_chart_metadata(path: &Path, mania_only: bool) -> MetadataScan {
    let Ok(text) = content_safety::read_text(path) else { return MetadataScan::Invalid; };
    if mania_only && !is_native_mania(&text) { return MetadataScan::OtherMode; }
    let mut section = String::new();
    let mut title = String::new();
    let mut artist = String::new();
    let mut creator = String::new();
    let mut version = String::new();
    let mut keys = 0usize;
    let mut overall_difficulty = 0.0;
    let mut hp = 5.0;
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
            } else if let Some(value) = line.strip_prefix("HPDrainRate:") {
                hp = value.trim().parse::<f64>().unwrap_or(5.0);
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
        return MetadataScan::Invalid;
    }

    let Some(directory) = path.parent() else { return MetadataScan::Invalid; };
    let background_path = content_safety::image_asset(directory, &background_file);
    let map_id = crate::profiles::chart_key_text(&text);
    let legacy_map_id = crate::profiles::legacy_map_key(path, &map_id);

    MetadataScan::Chart(SongDifficulty {
        map_id,
        legacy_map_id,
        title,
        artist,
        creator,
        version,
        keys,
        overall_difficulty,
        hp,
        // Index large external collections without running the gameplay parser,
        // converter, hold defaults or star calculator for every difficulty.
        stars: (!mania_only).then(|| star_rating_text(&text)),
        bpm,
        length_ms,
        object_count,
        osu_path: path.to_path_buf(),
        background_path,
    })
}

fn is_native_mania(text: &str) -> bool {
    let mut general = false;
    let mut mode = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            general = line.eq_ignore_ascii_case("[General]");
        } else if general {
            if let Some((key, value)) = line.split_once(':') {
                if key.trim() == "Mode" { mode = value.trim().parse::<u8>().ok(); }
            }
        }
    }
    mode == Some(3)
}

/// Position of a dan course within its pack, read from the `~ rank ~` part of
/// the difficulty name. Names without a known rank sort after the ranked ones.
fn dan_rank(version: &str) -> u32 {
    const NAMED: [&str; 6] = ["yoake", "yuugure", "yoru", "yami", "yume", "yokaze"];
    let Some(tag) = version.split('~').nth(1) else {
        return u32::MAX;
    };
    let tag = tag.trim().to_ascii_lowercase();
    if let Some(index) = NAMED.iter().position(|name| *name == tag) {
        return 11 + index as u32;
    }
    tag.trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .parse()
        .unwrap_or(u32::MAX)
}

fn star_rating_text(text: &str) -> f64 {
    let beatmap = LegacyBeatmapDecoder::new().decode(text);
    ManiaBeatmapConverter::new(&beatmap)
        .convert(&beatmap)
        .map_or(0.0, |mania| star_rating(&mania))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dan_courses_sort_by_rank() {
        assert!(dan_rank("a ~ 2nd ~") < dan_rank("b ~ 10th ~"));
        assert!(dan_rank("b ~ 10th ~") < dan_rank("c ~ Yoake ~"));
    }

    #[test]
    fn loads_the_bundled_map_packs() {
        // Test the source fixtures, not a packaged release beside the test
        // executable (which deliberately omits the Delete placeholder chart).
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/maps");
        let mut library = Library::default();
        library.scan_root(&root);
        assert_eq!(library.packs.len(), 5, "{:?}", library.packs);
        let stage3 = library
            .packs
            .iter()
            .find(|pack| pack.title.contains("Stage 3"))
            .expect("Stage 3 pack");
        // The source pack contains 16 playable charts plus one placeholder.
        assert_eq!(stage3.difficulties.len(), 17);
        assert_eq!(
            stage3.difficulties.iter().filter(|difficulty| {
                !difficulty.version.to_ascii_lowercase().contains("delete")
            }).count(),
            16
        );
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
        fs::write(source.join("audio.mp3"), b"ID3fixture").unwrap();
        image::DynamicImage::new_rgb8(1, 1).save(source.join("bg.jpg")).unwrap();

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
            archive.write_all(b"ID3fixture").unwrap();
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

    #[test]
    fn imports_reject_bad_archive_and_remove_only_the_new_directory() {
        use std::io::Write;
        let source = temp_import_dir("bad-osz-source"); let maps = temp_import_dir("bad-osz-maps");
        fs::create_dir(maps.join("existing")).unwrap(); fs::write(maps.join("existing/keep.txt"), b"keep").unwrap();
        let path = source.join("bad.osz");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        archive.start_file("a.osu", zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(MINIMAL_OSU.as_bytes()).unwrap();
        archive.start_file("../escape.txt", zip::write::SimpleFileOptions::default()).unwrap(); archive.write_all(b"bad").unwrap();
        archive.finish().unwrap(); let original = fs::read(&path).unwrap();
        assert!(import_map_file_into(&path, &maps).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(&maps).unwrap().count(), 1);
        assert_eq!(fs::read(maps.join("existing/keep.txt")).unwrap(), b"keep");
        fs::remove_dir_all(source).unwrap(); fs::remove_dir_all(maps).unwrap();
    }

    #[test]
    fn imports_standalone_chart_without_escaped_or_disguised_assets() {
        let source = temp_import_dir("bad-assets-source"); let maps = temp_import_dir("bad-assets-maps");
        fs::write(source.join("bad.mp3"), b"MZbad").unwrap();
        fs::write(source.join("a.osu"), MINIMAL_OSU.replace("audio.mp3", "bad.mp3").replace("bg.jpg", "../outside.jpg")).unwrap();
        let folder = import_map_file_into(&source.join("a.osu"), &maps).unwrap();
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
        fs::remove_dir_all(source).unwrap(); fs::remove_dir_all(maps).unwrap();
    }
}
