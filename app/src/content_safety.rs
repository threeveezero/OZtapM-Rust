//! Local, fail-closed content policy. Not an antivirus or a codec sandbox.
//! Nothing here executes files, invokes a shell, or uploads user content.
use anyhow::{anyhow, ensure, Context, Result};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};

pub const MAX_TEXT: u64 = 8 * 1024 * 1024;
const MAX_IMAGE: u64 = 32 * 1024 * 1024;
const MAX_MEDIA: u64 = 256 * 1024 * 1024;
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
const MAX_EXPANDED: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_PACK_PIXELS: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy)]
pub enum PackKind { Map, Skin }

fn extension(path: &Path) -> String {
    path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn image_extension(path: &Path) -> bool {
    matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff")
}

fn audio_extension(path: &Path) -> bool {
    matches!(extension(path).as_str(), "mp3" | "ogg" | "wav" | "flac")
}

fn file_limit(path: &Path) -> Option<u64> {
    if image_extension(path) { Some(MAX_IMAGE) }
    else if audio_extension(path) { Some(MAX_MEDIA) }
    else if matches!(extension(path).as_str(), "osu" | "osb" | "ini" | "txt" | "json") { Some(MAX_TEXT) }
    else { None }
}

/// Use Windows rules on every platform: reject ADS, UNC/drives, traversal,
/// device aliases, trailing-dot/space aliases, control characters and depth bombs.
pub fn relative_path(name: &str) -> Result<PathBuf> {
    let name = name.replace('\\', "/");
    ensure!(!name.is_empty() && name.len() <= 1024, "invalid content path");
    let mut output = PathBuf::new();
    let mut depth = 0;
    for part in name.split('/') {
        depth += 1;
        ensure!(depth <= 16 && !part.is_empty() && part != "." && part != ".."
            && part.len() <= 240 && !part.ends_with(['.', ' '])
            && !part.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)), "unsafe content path");
        let device = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        ensure!(!matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            && !(device.starts_with("COM") || device.starts_with("LPT"))
                .then(|| &device[3..]).is_some_and(|n| matches!(n, "1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")),
            "device path");
        output.push(part);
    }
    Ok(output)
}

fn is_link(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() { return true; }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 { return true; } // all reparse points
    }
    false
}

pub fn no_links(path: &Path) -> Result<()> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        ensure!(!is_link(&fs::symlink_metadata(ancestor)?), "linked content path");
    }
    Ok(())
}

pub fn open_file(path: &Path, limit: u64) -> Result<File> {
    no_links(path)?;
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file() && metadata.len() <= limit, "content size/type limit");
    Ok(file)
}

fn bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    open_file(path, limit)?.take(limit + 1).read_to_end(&mut output)?;
    ensure!(output.len() as u64 <= limit, "content grew past limit");
    ensure!(!output.starts_with(b"MZ") && !output.starts_with(b"\x7fELF")
        && !output.starts_with(b"#!"), "executable content");
    Ok(output)
}

pub fn read_text(path: &Path) -> Result<String> {
    let data = bytes(path, MAX_TEXT)?;
    // osu!stable skins commonly use UTF-16 or Windows-1252 INI files. Decode
    // only these passive legacy text types; charts/JSON stay strict UTF-8.
    let decoded = decode_text(&data, matches!(extension(path).as_str(), "ini" | "txt"))?;
    let text = decoded.trim_start_matches('\u{feff}');
    ensure!(!text.chars().any(|c| c.is_control() && !matches!(c, '\r'|'\n'|'\t')), "binary text");
    ensure!(text.lines().count() <= 200_000 && text.lines().all(|l| l.len() <= 16_384), "text complexity limit");
    if extension(path) == "json" { json_complexity(text)?; }
    if extension(path) == "osu" {
        ensure!(text.lines().take(8).any(|l| l.trim().starts_with("osu file format v")), "invalid chart header");
        // Bound values before the beatmap parser/geometry/autoplay generators.
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') { section = line; }
            if section == "[Difficulty]" {
                if let Some((key, value)) = line.split_once(':') {
                    if matches!(key.trim(), "CircleSize"|"OverallDifficulty"|"HPDrainRate"|"ApproachRate"|"SliderMultiplier"|"SliderTickRate") {
                        let number = value.trim().parse::<f64>()?;
                        ensure!(number.is_finite() && (0.0..=100.0).contains(&number), "invalid chart difficulty");
                        if key.trim() == "CircleSize" { ensure!((1.0..=18.0).contains(&number), "invalid key count"); }
                    }
                }
            }
            if matches!(section, "[HitObjects]"|"[TimingPoints]") && !line.starts_with('[') && !line.is_empty() && !line.starts_with("//") {
                for value in line.split(',').take(if section == "[HitObjects]" { 3 } else { 2 }) {
                    let number = value.trim().parse::<f64>()?;
                    ensure!(number.is_finite() && number.abs() <= 86_400_000.0, "invalid chart timing");
                }
                // Native sliders/holds must not request pathological repeats or end times.
                if section == "[HitObjects]" {
                    let fields: Vec<_> = line.split(',').collect();
                    if let Some(kind) = fields.get(3).and_then(|s| s.parse::<u32>().ok()) {
                        if kind & 2 != 0 {
                            if let Some(repeats) = fields.get(6) { ensure!(repeats.parse::<u32>()? <= 1000, "slider repeat limit"); }
                            if let Some(length) = fields.get(7) {
                                let length = length.parse::<f64>()?;
                                ensure!(length.is_finite() && (0.0..=1_000_000.0).contains(&length), "slider length limit");
                            }
                        }
                        if kind & (128 | 8) != 0 {
                            if let Some(end) = fields.get(5) {
                                let end = end.split(':').next().unwrap_or("").parse::<f64>()?;
                                ensure!(end.is_finite() && (0.0..=86_400_000.0).contains(&end), "hold/spinner time limit");
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(text.to_owned())
}

fn decode_text(data: &[u8], legacy: bool) -> Result<String> {
    if legacy && (data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff])) {
        ensure!(data.len() % 2 == 0, "invalid UTF-16 text length");
        let little = data.starts_with(&[0xff, 0xfe]);
        let words = data[2..].chunks_exact(2).map(|pair| {
            if little { u16::from_le_bytes([pair[0], pair[1]]) }
            else { u16::from_be_bytes([pair[0], pair[1]]) }
        });
        return std::char::decode_utf16(words).collect::<std::result::Result<String, _>>()
            .map_err(Into::into);
    }
    if let Ok(text) = std::str::from_utf8(data) { return Ok(text.to_owned()); }
    ensure!(legacy, "content must be UTF-8");
    const CP1252: [char; 32] = [
        '\u{20ac}', '\u{0081}', '\u{201a}', '\u{0192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02c6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008d}', '\u{017d}', '\u{008f}',
        '\u{0090}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02dc}', '\u{2122}', '\u{0161}', '\u{203a}', '\u{0153}', '\u{009d}', '\u{017e}', '\u{0178}',
    ];
    // Undefined CP1252 bytes map to control characters and are rejected by the
    // existing text check. This never interprets a script or executes content.
    Ok(data.iter().map(|&byte| if (0x80..=0x9f).contains(&byte) {
        CP1252[(byte - 0x80) as usize]
    } else { char::from(byte) }).collect())
}

fn json_complexity(text: &str) -> Result<()> {
    let (mut depth, mut nodes, mut quoted, mut escaped) = (0u32, 0u32, false, false);
    for c in text.chars() {
        if quoted {
            if escaped { escaped = false; }
            else if c == '\\' { escaped = true; }
            else if c == '"' { quoted = false; }
        } else {
            match c {
                '"' => { quoted = true; nodes += 1; }
                '['|'{' => { depth += 1; nodes += 1; }
                ']'|'}' => { depth = depth.checked_sub(1).ok_or_else(|| anyhow!("invalid JSON nesting"))?; }
                ',' => nodes += 1,
                _ => (),
            }
        }
        ensure!(depth <= 32 && nodes <= 100_000, "JSON complexity limit");
    }
    ensure!(depth == 0 && !quoted, "incomplete JSON");
    Ok(())
}

/// Resolve only local regular files beneath the owning pack, never links or URLs.
pub fn asset_path(root: &Path, name: &str) -> Option<PathBuf> {
    let relative = relative_path(name.trim()).ok()?;
    let candidate = root.join(relative);
    no_links(&candidate).ok()?;
    let canonical_root = root.canonicalize().ok()?;
    let canonical = candidate.canonicalize().ok()?;
    (canonical.starts_with(canonical_root) && candidate.is_file()).then_some(candidate)
}

pub fn image_asset(root: &Path, name: &str) -> Option<PathBuf> {
    let path = asset_path(root, name)?;
    (image_extension(&path) && open_file(&path, MAX_IMAGE).is_ok()).then_some(path)
}

pub fn audio_asset(root: &Path, name: &str) -> Option<PathBuf> {
    let path = asset_path(root, name)?;
    (audio_extension(&path) && validate_file(&path).is_ok()).then_some(path)
}

pub fn read_image(path: &Path) -> Result<image::RgbaImage> {
    ensure!(image_extension(path), "unsupported image");
    let data = bytes(path, MAX_IMAGE)?;
    let mut reader = image::ImageReader::new(Cursor::new(&data)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    // Existing hold-body textures are 138 x 40,000; cap total pixels instead
    // of rejecting those legitimate narrow sprites.
    limits.max_image_height = Some(65_536);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    // Check pixels before decoding (including RGBA conversion allocation).
    let (width, height) = image::ImageReader::new(Cursor::new(&data)).with_guessed_format()?.into_dimensions()?;
    ensure!(width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_PIXELS
        && width <= 8192 && height <= 65_536, "image dimensions limit");
    Ok(reader.decode()?.to_rgba8())
}

/// Returns decoded pixels for the pack-wide image budget. Audio checks inspect
/// signatures/size only: they do not prove the absence of codec vulnerabilities.
pub fn validate_file(path: &Path) -> Result<u64> {
    let limit = file_limit(path).ok_or_else(|| anyhow!("unsupported content type"))?;
    if image_extension(path) {
        let image = read_image(path)?;
        return Ok(u64::from(image.width()) * u64::from(image.height()));
    }
    if audio_extension(path) {
        let mut header = [0; 16];
        let count = open_file(path, limit)?.read(&mut header)?;
        let h = &header[..count];
        // osu!stable skin samples often use MP3/Ogg bytes with a .wav name.
        // Rodio detects the container from its header, so validate against the
        // same supported formats rather than requiring a matching extension.
        let valid = h.starts_with(b"ID3")
            || (h.len() >= 2 && h[0] == 0xff && h[1] & 0xe0 == 0xe0)
            || h.starts_with(b"OggS") || h.starts_with(b"fLaC")
            || (h.starts_with(b"RIFF") && h.get(8..12) == Some(b"WAVE"));
        ensure!(valid, "media signature mismatch");
    } else { read_text(path)?; }
    Ok(0)
}

pub fn new_import_folder(root: &Path, label: &str) -> Result<PathBuf> {
    fs::create_dir_all(root)?;
    no_links(root)?;
    let base: String = label.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-'|'_')).take(48).collect();
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| anyhow!("random import name: {e}"))?;
    let hex: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
    let folder = root.join(format!("import-{base}-{hex}"));
    fs::create_dir(&folder)?;
    Ok(folder)
}

/// Extract only supported data into a fresh private directory. A structural or
/// consumed-file validation failure rejects the entire import; callers remove
/// that fresh directory. Unsupported/unused extras are never written to disk.
pub fn extract_archive(path: &Path, target: &Path, kind: PackKind) -> Result<()> {
    no_links(target)?;
    let file = open_file(path, MAX_ARCHIVE)?;
    // Refuse giant central-directory entry counts before ZipArchive allocates
    // its entry index. ZIP64/multi-disk archives are intentionally unsupported.
    preflight_zip(&file)?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file))?;
    ensure!(archive.len() <= MAX_ENTRIES, "archive entry limit");
    let mut names = HashSet::new();
    let mut expanded = 0u64;
    let mut pixels = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?; // encrypted entries fail closed
        let name = entry.name().replace('\\', "/");
        // A conventional './' archive root is harmless. Keep relative_path's
        // strict rejection of traversal/ADS/device aliases for everything else.
        let name = name.trim_start_matches("./");
        if name.is_empty() && entry.is_dir() {
            let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
            ensure!(mode == 0 || mode == 0o040000, "archive link/special file");
            continue;
        }
        let relative = relative_path(name.strip_suffix('/').unwrap_or(&name))?;
        ensure!(names.insert(relative.to_string_lossy().to_lowercase()), "duplicate/aliased archive path");
        let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(mode == 0 || mode == 0o100000 || (mode == 0o040000 && entry.is_dir()), "archive link/special file");
        ensure!(!entry.encrypted(), "encrypted archive");
        if entry.is_dir() { continue; }
        expanded = expanded.checked_add(entry.size()).ok_or_else(|| anyhow!("archive size overflow"))?;
        ensure!(expanded <= MAX_EXPANDED && (entry.size() <= 1024 * 1024
            || entry.size() <= entry.compressed_size().saturating_mul(1000)), "archive expansion limit");
        let Some(limit) = file_limit(&relative) else { continue; };
        if matches!(kind, PackKind::Skin) && matches!(extension(&relative).as_str(), "osu"|"osb") { continue; }
        if matches!(kind, PackKind::Skin) && !skin_consumes_file(&relative) { continue; }
        // Legacy skins use empty audio files to suppress a default sound.
        // They contain nothing to validate/play; do not let one reject a skin.
        if matches!(kind, PackKind::Skin) && audio_extension(&relative) && entry.size() == 0 { continue; }
        ensure!(entry.size() <= limit, "archive file size limit");
        let output = target.join(&relative);
        if let Some(parent) = output.parent() { fs::create_dir_all(parent)?; no_links(parent)?; }
        let mut destination = OpenOptions::new().write(true).create_new(true).open(&output)?;
        let actual = std::io::copy(&mut (&mut entry).take(limit + 1), &mut destination)?;
        ensure!(actual == entry.size() && actual <= limit, "archive size mismatch");
        drop(destination);
        pixels += validate_file(&output).with_context(|| format!("validate content {}", relative.display()))?;
        ensure!(pixels <= MAX_PACK_PIXELS, "pack image budget exceeded");
    }
    Ok(())
}

fn skin_consumes_file(path: &Path) -> bool {
    // Do not reject a skin because a bundled readme or another client's unused
    // metadata has an unfamiliar encoding/syntax. Those files are not extracted.
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
    image_extension(path) || audio_extension(path)
        || name.eq_ignore_ascii_case("skin.ini")
        || name.eq_ignore_ascii_case("MainHUDComponents.json")
}

fn preflight_zip(file: &File) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut file = file.try_clone()?;
    let length = file.metadata()?.len();
    let tail_len = length.min(65_557);
    file.seek(SeekFrom::End(-(tail_len as i64)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let offset = tail.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(|| anyhow!("ZIP footer missing"))?;
    let end = tail.get(offset..).ok_or_else(|| anyhow!("ZIP footer"))?;
    ensure!(end.len() >= 22, "truncated ZIP footer");
    let u16_at = |i| u16::from_le_bytes([end[i], end[i+1]]);
    let u32_at = |i| u32::from_le_bytes([end[i], end[i+1], end[i+2], end[i+3]]);
    ensure!(22 + u16_at(20) as usize == end.len() && u16_at(4) == 0 && u16_at(6) == 0
        && u16_at(8) == u16_at(10) && usize::from(u16_at(10)) <= MAX_ENTRIES
        && u32_at(12) <= 16 * 1024 * 1024 && u32_at(16) != u32::MAX
        && u64::from(u32_at(16)) + u64::from(u32_at(12)) == length - tail_len + offset as u64,
        "unsupported ZIP layout/limits");
    file.rewind()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn fixture() -> PathBuf {
        let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"));
        new_import_folder(&target.join("content-tests"), "fixture").unwrap()
    }
    fn zip_at(root: &Path, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = root.join("test.osz");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        path
    }
    #[test] fn legacy_text_decoding_is_limited_to_passive_ini_and_text() {
        let root = fixture();
        let ini = root.join("skin.ini");
        fs::write(&ini, b"[General]\nName: Caf\xe9\n").unwrap();
        assert!(read_text(&ini).unwrap().contains("Café"));
        let json = root.join("MainHUDComponents.json");
        fs::write(&json, b"{\"Name\":\"Caf\xe9\"}").unwrap();
        assert!(read_text(&json).is_err());
        for bytes in [b"\xff\xfe\x41".as_slice(), b"\xff\xfe\x00\xd8".as_slice(),
            b"MZexecutable".as_slice(), b"[General]\0binary".as_slice()] {
            fs::write(&ini, bytes).unwrap(); assert!(read_text(&ini).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn unsafe_windows_paths_are_rejected() {
        for name in ["../a", "a/../b", "a\\..\\b", "/a", "C:\\a", "//server/a", "a:evil", "NUL.png", "COM1.txt", "LPT¹.png", "a./b", "a /b", "a//b", "a\0b"] {
            assert!(relative_path(name).is_err(), "{name}");
        }
        assert!(relative_path("Artist/日本語 map [4K].osu").is_ok());
    }
    #[test] fn traversal_archive_is_rejected_without_escape() {
        let root = fixture(); let target = new_import_folder(&root, "out").unwrap();
        let path = zip_at(&root, &[("../escape.txt", b"bad")]);
        assert!(extract_archive(&path, &target, PackKind::Map).is_err());
        assert!(!root.join("escape.txt").exists()); fs::remove_dir_all(root).unwrap();
    }
    #[test] fn supported_text_imports_but_executable_extras_are_not_extracted() {
        let root = fixture(); let target = new_import_folder(&root, "out").unwrap();
        let path = zip_at(&root, &[("a.osu", b"osu file format v14\n"), ("run.exe", b"MZbad"), ("run.ps1", b"bad")]);
        extract_archive(&path, &target, PackKind::Map).unwrap();
        assert!(target.join("a.osu").exists()); assert!(!target.join("run.exe").exists()); assert!(!target.join("run.ps1").exists());
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn rejects_disguised_executable_and_case_aliases() {
        let root = fixture(); let target = new_import_folder(&root, "out").unwrap();
        let path = zip_at(&root, &[("a.png", b"MZbad")]);
        assert!(extract_archive(&path, &target, PackKind::Skin).is_err());
        let path = zip_at(&root, &[("a.txt", b"one"), ("A.txt", b"two")]);
        assert!(extract_archive(&path, &target, PackKind::Skin).is_err()); fs::remove_dir_all(root).unwrap();
    }
    #[test] fn text_limits_and_nonfinite_chart_values_are_rejected() {
        let root = fixture(); let path = root.join("a.osu");
        for text in ["not a chart", "osu file format v14\n[Difficulty]\nCircleSize: NaN", "osu file format v14\n[TimingPoints]\ninf,1"] {
            fs::write(&path, text).unwrap(); assert!(read_text(&path).is_err());
        }
        fs::write(&path, format!("osu file format v14\n{}", "x".repeat(16_385))).unwrap(); assert!(read_text(&path).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn size_limits_apply_before_reading_and_invalid_audio_is_rejected() {
        let root = fixture(); let path = root.join("a.osu");
        File::create(&path).unwrap().set_len(MAX_TEXT + 1).unwrap(); assert!(read_text(&path).is_err());
        fs::write(root.join("fake.mp3"), b"MZfake").unwrap(); assert!(validate_file(&root.join("fake.mp3")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn asset_references_cannot_escape() {
        let root = fixture(); fs::write(root.join("ok.txt"), b"ok").unwrap();
        assert!(asset_path(&root, "ok.txt").is_some());
        assert!(asset_path(&root, "../ok.txt").is_none()); assert!(asset_path(&root, "https://host/a").is_none());
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn huge_image_dimensions_are_rejected() {
        let root = fixture(); let path = root.join("large.png");
        // Valid but over-width PNG (only 33 KB decoded, no giant allocation).
        image::RgbaImage::new(8193, 1).save(&path).unwrap();
        assert!(read_image(&path).unwrap_err().to_string().contains("dimensions")); fs::remove_dir_all(root).unwrap();
    }
    #[test] fn zip_header_counts_encryption_and_special_files_fail_closed() {
        let root = fixture();
        for policy in ["count", "encryption", "symlink"] {
            let target = new_import_folder(&root, policy).unwrap();
            let path = zip_at(&root, &[("a.txt", b"safe")]);
            let mut data = fs::read(&path).unwrap();
            let central = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
            let footer = data.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
            match policy {
                "count" => {
                    for start in [footer + 8, footer + 10] { data[start..start+2].copy_from_slice(&10_001u16.to_le_bytes()); }
                }
                "encryption" => { data[6] |= 1; data[central + 8] |= 1; }
                _ => {
                    data[central + 5] = 3; // Unix creator platform
                    data[central + 38..central + 42].copy_from_slice(&(0o120777u32 << 16).to_le_bytes());
                }
            }
            fs::write(&path, data).unwrap();
            assert!(extract_archive(&path, &target, PackKind::Map).is_err(), "{policy}");
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test] fn corrupted_zip_payload_is_rejected_by_crc() {
        let root = fixture(); let target = new_import_folder(&root, "out").unwrap();
        let path = zip_at(&root, &[("a.txt", b"safe")]);
        let mut data = fs::read(&path).unwrap();
        let start = 30 + u16::from_le_bytes([data[26], data[27]]) as usize + u16::from_le_bytes([data[28], data[29]]) as usize;
        data[start] ^= 1; fs::write(&path, data).unwrap();
        assert!(extract_archive(&path, &target, PackKind::Map).is_err()); fs::remove_dir_all(root).unwrap();
    }
    #[test] fn compression_bomb_is_rejected_before_extraction() {
        let root = fixture(); let target = new_import_folder(&root, "out").unwrap();
        let path = root.join("test.osz");
        let mut archive = zip::ZipWriter::new(File::create(&path).unwrap());
        archive.start_file("a.txt", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        archive.write_all(&vec![b'a'; 4 * 1024 * 1024]).unwrap(); archive.finish().unwrap();
        let error = extract_archive(&path, &target, PackKind::Map).unwrap_err().to_string();
        assert!(error.contains("expansion"), "{error}");
        assert!(!target.join("a.txt").exists()); fs::remove_dir_all(root).unwrap();
    }
    #[test] fn json_nesting_budget_ignores_delimiters_in_strings() {
        let root = fixture(); let path = root.join("MainHUDComponents.json");
        fs::write(&path, r#"{"name":"[[[[{{{{"}"#).unwrap(); assert!(read_text(&path).is_ok());
        fs::write(&path, format!("{}0{}", "[".repeat(40), "]".repeat(40))).unwrap(); assert!(read_text(&path).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[cfg(windows)]
    #[test] fn directory_junctions_are_rejected_without_following_them() {
        let root = fixture(); let source = root.join("source"); let link = root.join("link");
        fs::create_dir(&source).unwrap(); fs::write(source.join("a.txt"), "text").unwrap();
        let output = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&source).output().unwrap();
        assert!(output.status.success(), "junction fixture failed: {} {}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(asset_path(&root, "link/a.txt").is_none());
        assert!(open_file(&link.join("a.txt"), MAX_TEXT).is_err());
        fs::remove_dir(&link).unwrap(); fs::remove_dir_all(root).unwrap();
    }
}
