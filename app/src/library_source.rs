//! Opt-in, read-only osu!stable Songs source. One cancellable background scanner,
//! one pending request and one latest result. Never copy/write external files.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::content_safety;
use crate::library::{self, Library, SongDifficulty, SongPack};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanPhase { Discovering, Indexing, Complete, Failed }

#[derive(Clone, Debug)]
pub struct ScanProgress {
    pub phase: ScanPhase,
    pub entries: usize,
    pub folders: usize,
    pub total: usize,
    pub checked: usize,
    pub mania: usize,
    pub other_modes: usize,
    pub invalid: usize,
    pub unreadable: usize,
    pub current_file: String,
    started: Instant,
    finished_after: Option<Duration>,
}
impl Default for ScanProgress {
    fn default() -> Self {
        Self { phase: ScanPhase::Discovering, entries: 0, folders: 0, total: 0,
            checked: 0, mania: 0, other_modes: 0, invalid: 0, unreadable: 0,
            current_file: String::new(), started: Instant::now(), finished_after: None }
    }
}
impl ScanProgress {
    pub fn elapsed(&self) -> Duration { self.finished_after.unwrap_or_else(|| self.started.elapsed()) }
    pub fn running(&self) -> bool { matches!(self.phase, ScanPhase::Discovering | ScanPhase::Indexing) }
    /// No invented percentage while directory enumeration is still discovering files.
    pub fn fraction(&self) -> Option<f32> {
        if self.phase == ScanPhase::Discovering { None }
        else if self.total == 0 { Some(if self.running() { 0.0 } else { 1.0 }) }
        else { Some((self.checked as f32 / self.total as f32).clamp(0.0, 1.0)) }
    }
    pub fn headline(&self) -> String {
        let seconds = self.elapsed().as_secs();
        if self.phase == ScanPhase::Discovering {
            format!("Finding charts: {} .osu files, {} folders | {}:{:02} elapsed", self.total, self.folders, seconds / 60, seconds % 60)
        } else {
            format!("Checked {}/{} ({:.0}%) | {} mania found | {}:{:02} elapsed",
                self.checked, self.total, self.fraction().unwrap_or(0.0) * 100.0,
                self.mania, seconds / 60, seconds % 60)
        }
    }
    pub fn detail(&self) -> String {
        let current = if self.running() && !self.current_file.is_empty() {
            // Keep the filename visible even inside long beatmap-pack names.
            let tail: String = self.current_file.chars().rev().take(58).collect::<String>()
                .chars().rev().collect();
            format!(" | {tail}")
        } else { String::new() };
        format!("Skipped: {} non-mania, {} invalid, {} inaccessible/linked{}",
            self.other_modes, self.invalid, self.unreadable, current)
    }
    fn finish(&mut self, phase: ScanPhase) {
        self.phase = phase;
        self.finished_after = Some(self.started.elapsed());
    }
}

struct Request { generation: u64, path: PathBuf, progress: ScanProgress }
#[derive(Default)]
struct State {
    pending: Option<Request>,
    result: Option<(u64, Scan)>,
    progress: Option<(u64, ScanProgress)>,
    stop: bool,
}
struct Shared { state: Mutex<State>, wake: Condvar }

pub struct ExternalLibrary {
    shared: Arc<Shared>,
    generation: Arc<AtomicU64>,
    worker_available: bool,
    pub path: Option<PathBuf>,
    pub current: Library,
    pub status: String,
    pub progress: Option<ScanProgress>,
}

impl Default for ExternalLibrary {
    fn default() -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), wake: Condvar::new() });
        let generation = Arc::new(AtomicU64::new(0));
        let worker_shared = shared.clone();
        let worker_generation = generation.clone();
        let worker_available = std::thread::Builder::new().name("osu-library-scan".into()).spawn(move || {
            loop {
                let request = {
                    let mut state = worker_shared.state.lock().unwrap_or_else(|p| p.into_inner());
                    while state.pending.is_none() && !state.stop {
                        state = worker_shared.wake.wait(state).unwrap_or_else(|p| p.into_inner());
                    }
                    if state.stop { break; }
                    state.pending.take().unwrap()
                };
                let cancelled = || worker_generation.load(Ordering::Acquire) != request.generation;
                let mut publish = |progress: &ScanProgress, snapshot: Option<Library>| {
                    let mut state = worker_shared.state.lock().unwrap_or_else(|p| p.into_inner());
                    if cancelled() || state.stop { return; }
                    state.progress = Some((request.generation, progress.clone()));
                    if let Some(library) = snapshot {
                        state.result = Some((request.generation, Scan { library, available: true,
                            complete: false, progress: progress.clone(), ..Scan::default() }));
                    }
                };
                // A scanner failure must end the spinner and allow a later Rescan.
                let result = guarded_scan(|| scan_with_updates(&request.path, &cancelled,
                    ScanLimits::default(), request.progress.clone(), &mut publish));
                let mut state = worker_shared.state.lock().unwrap_or_else(|p| p.into_inner());
                if !cancelled() && !state.stop {
                    state.progress = Some((request.generation, result.progress.clone()));
                    state.result = Some((request.generation, result));
                }
            }
        }).is_ok();
        Self { shared, generation, worker_available, path: None, current: Library::default(),
            status: "Not connected. Choose osu!'s Songs folder to read mania maps in place.".into(), progress: None }
    }
}

impl ExternalLibrary {
    pub fn set_source(&mut self, path: Option<PathBuf>) {
        let changed = self.path != path;
        self.path = path;
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        state.pending = None;
        state.result = None;
        state.progress = None;
        self.progress = None;
        if changed || self.path.is_none() { self.current = Library::default(); }
        if let Some(path) = &self.path {
            if self.worker_available {
                self.status = "Finding charts. Mania maps will appear in song select as they are indexed.".into();
                let progress = ScanProgress::default();
                self.progress = Some(progress.clone());
                state.pending = Some(Request { generation, path: path.clone(), progress });
                self.shared.wake.notify_one();
            } else {
                self.status = "Scanner unavailable. Restart OZtapM to try again.".into();
            }
        } else {
            self.status = "Disconnected. Your osu! files and OZtapM replays were kept.".into();
        }
    }

    pub fn rescan(&mut self) {
        // Repeated clicks must not keep cancelling/restarting the same scan.
        if !self.progress.as_ref().is_some_and(ScanProgress::running) {
            self.set_source(self.path.clone());
        }
    }

    /// Called only outside play/results, so a scan cannot replace a playing map.
    pub fn poll(&mut self) -> bool {
        let (progress, result) = {
            let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
            (state.progress.take(), state.result.take())
        };
        if let Some((generation, progress)) = progress {
            if generation == self.generation.load(Ordering::Acquire) { self.progress = Some(progress); }
        }
        let Some((generation, result)) = result else { return false; };
        if generation != self.generation.load(Ordering::Acquire) { return false; }
        if result.failed {
            self.status = "Scan failed. Maps already listed were kept. Click Rescan to retry.".into();
            return false;
        }
        self.current = result.library;
        let count: usize = self.current.packs.iter().map(|p| p.difficulties.len()).sum();
        self.status = if !result.complete {
            format!("{count} mania charts available so far. Click SONG SELECT; indexing continues.")
        } else if !result.available {
            "Folder unavailable or linked. Choose the original Songs folder, then Rescan.".into()
        } else if result.limited {
            format!("{count} mania charts indexed (scan limit reached). Click SONG SELECT.")
        } else if count == 0 {
            "No mania charts found. Check the skipped counts and choose osu!stable's Songs folder.".into()
        } else {
            format!("{count} mania charts ready. Click SONG SELECT to browse. No files copied.")
        };
        true
    }
}

impl Drop for ExternalLibrary {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        state.stop = true;
        state.pending = None;
        self.shared.wake.notify_one();
    }
}

/// Accept either an explicitly selected osu! install directory or Songs itself.
pub fn songs_folder(selected: &Path) -> Option<PathBuf> {
    content_safety::no_links(selected).ok()?;
    let root = if selected.join("Songs").is_dir() { selected.join("Songs") } else { selected.to_path_buf() };
    content_safety::no_links(&root).ok()?;
    root.is_dir().then(|| root.canonicalize().ok()).flatten()
}

#[derive(Clone, Copy)]
struct ScanLimits { entries: usize, charts: usize, depth: usize }
impl Default for ScanLimits {
    fn default() -> Self { Self { entries: 500_000, charts: 50_000, depth: 4 } }
}
#[derive(Default)]
struct Scan { library: Library, available: bool, limited: bool, complete: bool,
    failed: bool, progress: ScanProgress }

#[cfg(test)]
fn scan(selected: &Path, cancelled: &impl Fn() -> bool, limits: ScanLimits) -> Scan {
    scan_with_updates(selected, cancelled, limits, ScanProgress::default(), &mut |_, _| {})
}

fn guarded_scan(work: impl FnOnce() -> Scan) -> Scan {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        let mut progress = ScanProgress::default(); progress.finish(ScanPhase::Failed);
        Scan { failed: true, complete: true, progress, ..Scan::default() }
    })
}

fn scan_with_updates(
    selected: &Path, cancelled: &impl Fn() -> bool, limits: ScanLimits,
    mut progress: ScanProgress, publish: &mut impl FnMut(&ScanProgress, Option<Library>),
) -> Scan {
    let mut result = Scan { complete: true, ..Scan::default() };
    let Some(root) = songs_folder(selected) else {
        progress.finish(ScanPhase::Failed); result.progress = progress; return result;
    };
    if cancelled() || fs::read_dir(&root).is_err() {
        progress.finish(ScanPhase::Failed); result.progress = progress; return result;
    }
    result.available = true;
    let mut pending = vec![(root.clone(), 0usize, root.clone())];
    let mut charts = Vec::new();
    let mut entries_left = limits.entries;
    let mut last_progress = Instant::now();
    publish(&progress, None);
    // First enumerate paths only, so the indexing percentage has a real total.
    while let Some((directory, depth, pack)) = pending.pop() {
        if cancelled() { return Scan::default(); }
        if content_safety::no_links(&directory).is_err() { progress.unreadable += 1; continue; }
        let Ok(entries) = fs::read_dir(&directory) else { progress.unreadable += 1; continue; };
        progress.folders += 1;
        progress.current_file = display_relative(&root, &directory);
        for entry in entries {
            if cancelled() { return Scan::default(); }
            if entries_left == 0 { result.limited = true; break; }
            entries_left -= 1;
            progress.entries += 1;
            let Ok(entry) = entry else { progress.unreadable += 1; continue; };
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { progress.unreadable += 1; continue; };
            if kind.is_symlink() {
                progress.unreadable += 1; continue;
            }
            if kind.is_dir() {
                if content_safety::no_links(&path).is_err() { progress.unreadable += 1; continue; }
                if depth < limits.depth {
                    let owner = if depth == 0 { path.clone() } else { pack.clone() };
                    pending.push((path, depth + 1, owner));
                } else { result.limited = true; }
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("osu")) {
                // The bounded chart reader rechecks every path component before
                // opening. Do not stat all parents of irrelevant audio/video files.
                charts.push((path, pack.clone()));
                progress.total = charts.len();
            }
            if last_progress.elapsed() >= Duration::from_millis(100) {
                publish(&progress, None); last_progress = Instant::now();
            }
        }
        if entries_left == 0 { result.limited = true; break; }
    }
    progress.phase = ScanPhase::Indexing;
    progress.current_file.clear();
    publish(&progress, None);
    let mut packs: BTreeMap<PathBuf, Vec<SongDifficulty>> = BTreeMap::new();
    let mut last_snapshot = Instant::now();
    let mut published_mania = 0;
    for (path, pack) in charts {
        if cancelled() { return Scan::default(); }
        if progress.mania >= limits.charts { result.limited = true; break; }
        progress.current_file = display_relative(&root, &path);
        // Publish before reading a slow file, not only after it finishes.
        if last_progress.elapsed() >= Duration::from_millis(100) {
            publish(&progress, None); last_progress = Instant::now();
        }
        match library::scan_chart_metadata(&path, true) {
            library::MetadataScan::Chart(map) => {
                progress.mania += 1;
                packs.entry(pack).or_default().push(map);
            }
            library::MetadataScan::OtherMode => progress.other_modes += 1,
            library::MetadataScan::Invalid => progress.invalid += 1,
        }
        progress.checked += 1;
        let first = progress.mania > 0 && published_mania == 0;
        if first || (progress.mania > published_mania && last_snapshot.elapsed() >= Duration::from_secs(1)) {
            if cancelled() { return Scan::default(); }
            publish(&progress, Some(library_from_packs(&packs)));
            published_mania = progress.mania;
            last_snapshot = Instant::now(); last_progress = Instant::now();
        } else if last_progress.elapsed() >= Duration::from_millis(100) {
            publish(&progress, None); last_progress = Instant::now();
        }
    }
    if cancelled() { return Scan::default(); }
    result.library = library_from_packs(&packs);
    progress.finish(ScanPhase::Complete);
    result.progress = progress;
    result
}

fn display_relative(root: &Path, path: &Path) -> String {
    // Bounded, display-only text; never used to reopen/resolve a path.
    let text = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    text.chars().rev().filter(|c| !c.is_control()).take(180).collect::<String>()
        .chars().rev().collect()
}

fn library_from_packs(packs: &BTreeMap<PathBuf, Vec<SongDifficulty>>) -> Library {
    let mut library = Library::default();
    for maps in packs.values() {
        let mut difficulties = maps.clone();
        difficulties.sort_by(|a, b| a.keys.cmp(&b.keys).then_with(|| a.version.cmp(&b.version)));
        if let Some(first) = difficulties.first() {
            library.packs.push(SongPack {
                title: first.title.clone(), artist: first.artist.clone(), difficulties,
            });
        }
    }
    library.packs.sort_by(|a, b| a.artist.cmp(&b.artist).then_with(|| a.title.cmp(&b.title)));
    library
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use crate::profiles::{self, Input, Profiles, Record};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/external-source-tests")
                .join(format!("{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    fn chart(mode: Option<u8>, title: &str) -> String {
        let mode = mode.map(|mode| format!("Mode: {mode}\n")).unwrap_or_default();
        format!("osu file format v14\n\n[General]\n{mode}AudioFilename: audio.mp3\n\n[Metadata]\nTitle: {title}\nArtist: Test\nCreator: Mapper\nVersion: Normal\n\n[Difficulty]\nCircleSize: 4\nOverallDifficulty: 5\nHPDrainRate: 5\n\n[Events]\n0,0,\"bg.png\",0,0\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n64,192,1000,1,0,0:0:0:0:\n192,192,1500,1,0,0:0:0:0:\n")
    }
    fn write_pack(root: &Path) -> PathBuf {
        let pack = root.join("Songs/123 mixed modes");
        fs::create_dir_all(&pack).unwrap();
        fs::write(pack.join("mania.OSU"), chart(Some(3), "Mania")).unwrap();
        for mode in 0..3 { fs::write(pack.join(format!("mode{mode}.osu")), chart(Some(mode), "Not mania")).unwrap(); }
        fs::write(pack.join("missing-mode.osu"), chart(None, "Not mania")).unwrap();
        fs::write(pack.join("broken.osu"), b"MZnot a beatmap").unwrap();
        fs::write(pack.join("audio.mp3"), b"ID3fixture").unwrap();
        image::DynamicImage::new_rgb8(1, 1).save(pack.join("bg.png")).unwrap();
        pack
    }
    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn collect(root: &Path, current: &Path, output: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(current).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() { collect(root, &path, output); }
                else { output.insert(path.strip_prefix(root).unwrap().to_owned(), fs::read(path).unwrap()); }
            }
        }
        let mut output = BTreeMap::new(); collect(root, root, &mut output); output
    }

    #[test]
    fn scanner_is_mania_only_and_references_original_files_without_writes() {
        let fixture = Fixture::new();
        let pack = write_pack(&fixture.0);
        let before = snapshot(&fixture.0);
        let result = scan(&fixture.0, &|| false, ScanLimits::default());
        assert!(result.available && !result.limited);
        assert_eq!(result.library.packs.len(), 1);
        let maps = &result.library.packs[0].difficulties;
        assert_eq!(maps.len(), 1);
        assert_eq!(maps[0].title, "Mania");
        assert!(maps[0].stars.is_none(), "external indexing must not eagerly decode/rate charts");
        assert_eq!(profiles::map_key(&maps[0].osu_path).as_ref(), Some(&maps[0].map_id));
        assert!(maps[0].legacy_map_id.is_some());
        assert!(profiles::legacy_map_key(&maps[0].osu_path, &profiles::chart_key_text("other revision")).is_none());
        assert_eq!(maps[0].osu_path.canonicalize().unwrap(), pack.join("mania.OSU").canonicalize().unwrap());
        assert_eq!(maps[0].background_path.as_ref().unwrap().canonicalize().unwrap(), pack.join("bg.png").canonicalize().unwrap());
        let loaded = crate::load_game_source(Some(&maps[0].osu_path), None).unwrap();
        assert_eq!(loaded.map_id.as_ref(), Some(&maps[0].map_id));
        assert_eq!(loaded.audio_path.unwrap().canonicalize().unwrap(), pack.join("audio.mp3").canonicalize().unwrap());
        assert_eq!(snapshot(&fixture.0), before, "scanner/loader must not create, copy or change external files");
    }

    #[test]
    fn merging_hides_duplicate_content_and_keeps_local_copies_first() {
        let fixture = Fixture::new(); write_pack(&fixture.0);
        let external = scan(&fixture.0, &|| false, ScanLimits::default()).library;
        let mut local = external.clone();
        local.packs[0].difficulties[0].osu_path = PathBuf::from("local/original.osu");
        let merged = local.with_external(&external);
        assert_eq!(merged.packs.len(), 1);
        assert_eq!(merged.packs[0].difficulties[0].osu_path, PathBuf::from("local/original.osu"));
        assert_eq!(Library::default().with_external(&external).packs.len(), 1);
    }

    #[test]
    fn progress_has_real_totals_skips_and_partial_maps_before_completion() {
        let fixture = Fixture::new(); write_pack(&fixture.0);
        let mut events = Vec::new();
        let result = scan_with_updates(&fixture.0, &|| false, ScanLimits::default(),
            ScanProgress::default(), &mut |progress, library| {
                events.push((progress.clone(), library.map(|lib| lib.packs.iter()
                    .map(|pack| pack.difficulties.len()).sum::<usize>())));
            });
        assert!(result.available && result.complete && !result.failed);
        assert_eq!(result.progress.phase, ScanPhase::Complete);
        assert_eq!(result.progress.total, 6);
        assert_eq!(result.progress.checked, 6);
        assert_eq!(result.progress.mania, 1);
        assert_eq!(result.progress.other_modes, 4);
        assert_eq!(result.progress.invalid, 1);
        assert_eq!(result.progress.fraction(), Some(1.0));
        assert!(result.progress.headline().contains("6/6 (100%)"));
        assert!(result.progress.detail().contains("4 non-mania, 1 invalid"));
        assert!(events.iter().any(|(p, _)| p.phase == ScanPhase::Discovering && p.fraction().is_none()));
        assert!(events.iter().any(|(p, _)| p.phase == ScanPhase::Indexing && p.checked == 0 && p.total == 6));
        assert!(events.iter().any(|(p, maps)| p.running() && *maps == Some(1)),
            "maps must be published while scan is still running");
        assert!(events.iter().any(|(p, maps)| !p.current_file.is_empty() && maps.is_some()));
    }

    #[test]
    fn empty_library_and_scanner_failure_end_the_spinner() {
        let fixture = Fixture::new();
        let result = scan(&fixture.0, &|| false, ScanLimits::default());
        assert!(result.available && result.complete && result.library.packs.is_empty());
        assert!(!result.progress.running());
        assert_eq!(result.progress.fraction(), Some(1.0));
        let result = guarded_scan(|| panic!("injected scanner failure"));
        assert!(result.failed && result.complete && !result.progress.running());
        assert_eq!(result.progress.phase, ScanPhase::Failed);
        // A failure is a result, not a dead worker that silently stays busy.
        assert!(!guarded_scan(|| scan(&fixture.0, &|| false, ScanLimits::default())).failed);
    }

    #[test]
    fn poll_exposes_progress_without_replacing_the_library_or_restarting() {
        let fixture = Fixture::new(); write_pack(&fixture.0);
        let mut source = ExternalLibrary::default();
        source.path = Some(fixture.0.clone());
        source.progress = Some(ScanProgress::default());
        let generation = source.generation.load(Ordering::Acquire);
        source.rescan();
        assert_eq!(source.generation.load(Ordering::Acquire), generation);
        let mut progress = ScanProgress::default();
        progress.total = 12; progress.checked = 5; progress.mania = 3;
        progress.phase = ScanPhase::Indexing;
        source.shared.state.lock().unwrap().progress = Some((generation, progress));
        assert!(!source.poll(), "progress-only event must not request a heavy library merge");
        assert_eq!(source.progress.as_ref().unwrap().checked, 5);
        assert!(source.current.packs.is_empty());
        source.set_source(None);
        source.shared.state.lock().unwrap().progress = Some((generation, ScanProgress::default()));
        assert!(!source.poll());
        assert!(source.progress.is_none(), "stale progress must not revive a disconnected scan");
    }

    #[test]
    fn progress_duration_freezes_on_completion_and_limits_do_not_claim_full_completion() {
        let mut progress = ScanProgress::default();
        progress.phase = ScanPhase::Indexing;
        progress.total = 10; progress.checked = 4;
        assert_eq!(progress.fraction(), Some(0.4));
        progress.finish(ScanPhase::Complete);
        let elapsed = progress.elapsed();
        assert_eq!(progress.elapsed(), elapsed);
        assert_eq!(progress.fraction(), Some(0.4));
        let fixture = Fixture::new(); write_pack(&fixture.0);
        fs::write(fixture.0.join("Songs/123 mixed modes/second.osu"), chart(Some(3), "Second")).unwrap();
        let limited = scan(&fixture.0, &|| false, ScanLimits { entries: 100, charts: 1, depth: 4 });
        assert!(limited.limited && !limited.progress.running());
        assert!(limited.progress.checked < limited.progress.total);
    }

    #[test]
    fn real_worker_reaches_final_counts_and_empty_or_failed_results_are_actionable() {
        let fixture = Fixture::new(); write_pack(&fixture.0);
        let mut source = ExternalLibrary::default();
        source.set_source(Some(fixture.0.clone()));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            source.poll();
            if source.progress.as_ref().is_some_and(|p| !p.running()) { break; }
            assert!(Instant::now() < deadline, "worker stuck: {}", source.status);
            std::thread::yield_now();
        }
        let progress = source.progress.as_ref().unwrap();
        assert_eq!((progress.checked, progress.total, progress.mania), (6, 6, 1));
        assert!(source.status.contains("ready") && source.status.contains("SONG SELECT"));
        assert_eq!(source.current.packs.len(), 1);
        let generation = source.generation.load(Ordering::Acquire);
        let failed = guarded_scan(|| panic!("test failure after partial results"));
        {
            let mut state = source.shared.state.lock().unwrap();
            state.progress = Some((generation, failed.progress.clone()));
            state.result = Some((generation, failed));
        }
        assert!(!source.poll());
        assert!(!source.progress.as_ref().unwrap().running());
        assert!(source.status.contains("failed") && source.status.contains("Rescan"));
        assert_eq!(source.current.packs.len(), 1, "worker failure must preserve usable maps");
        let empty = Fixture::new();
        let scan = scan(&empty.0, &|| false, ScanLimits::default());
        {
            let mut state = source.shared.state.lock().unwrap();
            state.progress = Some((generation, scan.progress.clone()));
            state.result = Some((generation, scan));
        }
        assert!(source.poll());
        assert!(source.status.contains("No mania charts found"));
    }

    #[test]
    fn external_chart_assets_cannot_escape_the_pack_or_load_disguised_audio() {
        let fixture = Fixture::new(); let pack = write_pack(&fixture.0);
        fs::write(pack.join("mania.OSU"), chart(Some(3), "Mania")
            .replace("audio.mp3", "../outside.mp3").replace("bg.png", "../outside.png")).unwrap();
        let result = scan(&fixture.0, &|| false, ScanLimits::default());
        let map = result.library.first_difficulty().unwrap();
        let loaded = crate::load_game_source(Some(&map.osu_path), None).unwrap();
        assert!(loaded.audio_path.is_none() && loaded.background_path.is_none());
        fs::write(pack.join("mania.OSU"), chart(Some(3), "Mania")).unwrap();
        fs::write(pack.join("audio.mp3"), b"MZnot audio").unwrap();
        assert!(crate::load_game_source(Some(&pack.join("mania.OSU")), None).unwrap().audio_path.is_none());
    }

    #[test]
    fn cancelled_unavailable_and_bounded_scans_do_not_expose_unbounded_work() {
        let fixture = Fixture::new(); write_pack(&fixture.0);
        assert!(!scan(&fixture.0.join("missing"), &|| false, ScanLimits::default()).available);
        assert!(scan(&fixture.0, &|| true, ScanLimits::default()).library.packs.is_empty());
        let limited = scan(&fixture.0, &|| false, ScanLimits { entries: 1, charts: 10, depth: 4 });
        assert!(limited.available && limited.limited);
        let limited = scan(&fixture.0, &|| false, ScanLimits { entries: 100, charts: 10, depth: 0 });
        assert!(limited.limited && limited.library.packs.is_empty());
    }

    #[test]
    fn stale_scan_cannot_reconnect_after_disconnect_or_replace_latest_selection() {
        let first = Fixture::new(); write_pack(&first.0);
        let second = Fixture::new(); write_pack(&second.0);
        let mut source = ExternalLibrary::default();
        assert!(source.worker_available);
        source.set_source(Some(first.0.clone()));
        source.set_source(None);
        assert!(source.current.packs.is_empty() && !source.poll());
        source.set_source(Some(first.0.clone()));
        source.set_source(Some(second.0.clone()));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source.poll() {
            assert!(Instant::now() < deadline, "scanner did not return");
            std::thread::yield_now();
        }
        let map = source.current.first_difficulty().unwrap();
        assert!(map.osu_path.starts_with(second.0.canonicalize().unwrap()));
        source.set_source(None);
        assert!(source.current.packs.is_empty());
        source.set_source(Some(second.0.join("offline")));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !source.poll() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(source.current.packs.is_empty() && source.status.contains("unavailable"));
    }

    #[test]
    fn replay_is_saved_after_song_disappears_and_reconnects_on_redownload() {
        let fixture = Fixture::new();
        let pack = write_pack(&fixture.0);
        let scan_result = scan(&fixture.0, &|| false, ScanLimits::default());
        let map = scan_result.library.first_difficulty().unwrap();
        let game = crate::load_game_source(Some(&map.osu_path), None).unwrap();
        // The chart disappears after being loaded, before the play is saved.
        fs::remove_file(pack.join("mania.OSU")).unwrap();
        let replay_root = fixture.0.join("OZtapM/OZtap DATA/Profiles");
        let mut profiles = Profiles::load(Some(replay_root.clone()), "");
        assert!(profiles.can_save());
        let record = Record { map: game.map_id.unwrap(), time: profiles::now(), score: 123,
            accuracy: 1.0, combo: 2, rank: "X".into(), health: 1.0, rate: 1.0,
            failed: false, mods: String::new(), label: "Mania [Normal]".into(), creator: "Mapper".into(),
            counts: Vec::new(), pauses: Some((0, 0.0)), replay_id: profiles::new_replay_id() };
        let inputs = vec![Input { time: 1000.0, column: 0, pressed: true }];
        profiles.save_replay(&record, &inputs);
        profiles.add_record(record.clone());
        assert_eq!(profiles.load_replay(0, &record), Some(inputs.clone()));
        assert!(scan(&fixture.0.join("Songs"), &|| false, ScanLimits::default()).library.packs.is_empty());
        // Same website chart in a different folder, filename and line endings.
        let restored = fixture.0.join("Songs/downloaded again"); fs::create_dir(&restored).unwrap();
        fs::write(restored.join("renamed.osu"), chart(Some(3), "Mania").replace('\n', "\r\n")).unwrap();
        let result = scan(&fixture.0.join("Songs"), &|| false, ScanLimits::default());
        let restored_map = result.library.first_difficulty().unwrap();
        assert_eq!(restored_map.map_id, record.map);
        let reloaded = Profiles::load(Some(replay_root), "");
        assert_eq!(reloaded.records_for_chart(&restored_map.map_id, restored_map.legacy_map_id.as_deref()), vec![(0, record.clone())]);
        assert_eq!(reloaded.load_replay(0, &record), Some(inputs));
        fs::write(restored.join("renamed.osu"), chart(Some(3), "Mania").replace(",1000,", ",1050,")).unwrap();
        let revised = scan(&fixture.0.join("Songs"), &|| false, ScanLimits::default());
        assert!(reloaded.records_for_chart(&revised.library.first_difficulty().unwrap().map_id, None).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn junctions_inside_songs_are_not_traversed() {
        let fixture = Fixture::new();
        let outside = fixture.0.join("outside"); fs::create_dir(&outside).unwrap();
        fs::write(outside.join("mania.osu"), chart(Some(3), "Outside")).unwrap();
        let songs = fixture.0.join("Songs"); fs::create_dir(&songs).unwrap();
        let link = songs.join("linked pack");
        // cmd's built-in treats forward slashes in arguments as switches.
        let result = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"])
            .arg(link.to_string_lossy().replace('/', "\\"))
            .arg(outside.to_string_lossy().replace('/', "\\")).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert!(scan(&songs, &|| false, ScanLimits::default()).library.packs.is_empty());
        assert!(songs_folder(&link).is_none());
        fs::remove_dir(&link).unwrap();
        assert!(outside.join("mania.osu").is_file());
    }
}
