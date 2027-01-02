//! Song-browser state and a single latest-request, read-only chart-detail worker.
//! Previewing never creates gameplay results, replay files or score events.
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::library::Library;

pub const ROWS: usize = 4;
pub type Pick = (usize, usize);

const HOVER_SECONDS: f32 = 0.20;
#[derive(Clone, Debug)]
struct HoverSlide { from: f32, to: f32, since: Instant }
impl HoverSlide {
    fn value(&self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.since).as_secs_f32() / HOVER_SECONDS).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t)
    }
}

#[derive(Default)]
pub struct Browser {
    pub rows: Vec<Pick>,
    pub first: usize,
    pub keys: Option<usize>,
    pub query: String,
    pub searching: bool,
    pub chart_view: bool,
    pub transport: bool,
    pub paused: bool,
    pub hovered: Option<Pick>,
    slides: std::collections::HashMap<Pick, HoverSlide>,
    pub requested: Option<String>,
    pub loading: Option<String>,
    pub failed_details: std::collections::HashSet<String>,
    pub detail: Option<ChartDetail>,
    pub error: Option<String>,
    pub preview_started: Option<Instant>,
    pub preview_offset: f64,
    pub loop_unavailable: bool,
    /// A seek belongs to this chart, including while its detail worker loads.
    pub transport_chart: Option<String>,
    pub preview_fade: crate::menu_music::Fade,
    scrub: Option<f64>,
}

impl Browser {
    pub fn rebuild(&mut self, library: &Library, selected: Pick) -> Option<Pick> {
        let words: Vec<_> = self.query.split_whitespace().map(str::to_lowercase).collect();
        self.rows = library.packs.iter().enumerate().flat_map(|(p, pack)| {
            pack.difficulties.iter().enumerate().filter_map(|(d, map)| {
                if self.keys.is_some_and(|keys| keys != map.keys) { return None; }
                if words.is_empty() { return Some((p, d)); }
                let text = format!("{} {} {} {} {}K", map.title, map.artist, map.creator, map.version, map.keys).to_lowercase();
                words.iter().all(|word| text.contains(word)).then_some((p, d))
            }).collect::<Vec<_>>()
        }).collect();
        self.first = self.first.min(self.rows.len().saturating_sub(ROWS));
        let visible = &self.rows[self.first..self.rows.len().min(self.first + ROWS)];
        self.slides.retain(|pick, _| visible.contains(pick));
        if !self.hovered.is_some_and(|pick| visible.contains(&pick)) { self.set_hover(None); }
        if self.rows.contains(&selected) { Some(selected) } else { self.rows.first().copied() }
    }

    pub fn reveal(&mut self, selected: Pick) {
        if let Some(index) = self.rows.iter().position(|pick| *pick == selected) {
            if index < self.first { self.first = index; }
            if index >= self.first + ROWS { self.first = index + 1 - ROWS; }
        }
    }

    pub fn step(&self, selected: Pick, direction: i32) -> Option<Pick> {
        let index = self.rows.iter().position(|pick| *pick == selected).unwrap_or(0);
        let next = (index as i64 + i64::from(direction)).clamp(0, self.rows.len().saturating_sub(1) as i64) as usize;
        self.rows.get(next).copied()
    }

    pub fn toggle_keys(&mut self, keys: usize) {
        self.keys = if self.keys == Some(keys) { None } else { Some(keys) };
        self.first = 0;
    }

    pub fn set_hover(&mut self, pick: Option<Pick>) {
        self.set_hover_at(pick, Instant::now());
    }

    pub(crate) fn set_hover_at(&mut self, pick: Option<Pick>, now: Instant) {
        self.slides.retain(|_, slide| slide.to != 0.0 || slide.value(now) > 0.0);
        if self.hovered != pick {
            for (key, slide) in &mut self.slides {
                let to = if Some(*key) == pick { 1.0 } else { 0.0 };
                if slide.to != to { *slide = HoverSlide { from: slide.value(now), to, since: now }; }
            }
            if let Some(pick) = pick {
                self.slides.entry(pick).or_insert(HoverSlide { from: 0.0, to: 1.0, since: now });
            }
            self.hovered = pick;
        }
    }

    pub fn expansion(&self, pick: Pick) -> f32 {
        self.slides.get(&pick).map_or(0.0, |slide| slide.value(Instant::now()))
    }

    pub fn visual_time(&self, rate: f64) -> f64 {
        if let Some(target) = self.scrub { return target; }
        self.preview_offset + if self.audio_paused() { 0.0 } else {
            self.preview_started.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0 * rate)
        }
    }

    pub fn scrubbing(&self) -> bool { self.scrub.is_some() }
    pub fn scrub_target(&self) -> Option<f64> { self.scrub }
    pub fn audio_paused(&self) -> bool { self.paused || self.scrubbing() }
    pub fn begin_scrub(&mut self) { self.scrub.get_or_insert(self.preview_offset); }
    pub fn move_scrub(&mut self, time: f64) {
        if let Some(target) = &mut self.scrub { *target = time.max(0.0); }
    }
    pub fn end_scrub(&mut self) -> Option<f64> {
        let target = self.scrub.take()?;
        self.preview_offset = target;
        self.preview_started = Some(Instant::now());
        Some(target)
    }

    pub fn preview_opacity(&self) -> f32 { self.preview_fade.value(Instant::now()) }

    pub fn initial_preview_time(&self, detail: &ChartDetail) -> Option<f64> {
        (self.transport_chart.as_ref() != Some(&detail.id)).then_some(detail.middle)
    }

    pub fn loop_restart(&self, detail: &ChartDetail, time: f64, audio_ended: bool) -> Option<f64> {
        // Never yank a seek back to a fixed middle+15s window. All chart times
        // remain watchable; restart only at the actual chart/audio end.
        let end = detail.end + 500.0;
        (end > detail.middle + 500.0 && (time >= end || audio_ended))
            .then_some(if self.transport_chart.as_ref() == Some(&detail.id) { 0.0 } else { detail.middle })
    }
}

/// Exact horizontal fill for a star, including arbitrary fractional ratings.
pub fn star_fill(rating: f64, index: usize) -> f32 {
    if !rating.is_finite() { 0.0 } else { (rating - index as f64).clamp(0.0, 1.0) as f32 }
}

pub fn percent_step(value: f64, direction: i32) -> f64 {
    ((value * 100.0).round() as i32 + direction).clamp(0, 100) as f64 / 100.0
}

/// Scrub capture follows horizontal movement even outside the seek bar's Y.
pub fn seek_percent(local_x: f32) -> u8 {
    (((local_x - 770.0) / 552.0 * 100.0).round().clamp(0.0, 100.0)) as u8
}

#[derive(Clone, Debug)]
pub struct PreviewNote { pub start: f64, pub end: f64, pub column: usize }
#[derive(Clone, Debug)]
pub struct ChartDetail {
    pub id: String,
    pub keys: usize,
    pub stars: f64,
    pub hp: f64,
    pub notes: Vec<PreviewNote>,
    pub prefix_end: Vec<f64>,
    pub middle: f64,
    pub end: f64,
    pub beatmap: oztapm_engine::mania_beatmap::ManiaBeatmap,
}

impl ChartDetail {
    pub fn visible_notes(&self, time: f64, ahead: f64) -> &[PreviewNote] {
        let start = self.prefix_end.partition_point(|end| *end < time - 120.0);
        let end = self.notes.partition_point(|note| note.start <= time + ahead);
        &self.notes[start.min(end)..end]
    }
}

struct Request { generation: u64, id: String, path: PathBuf }
#[derive(Default)]
struct State { pending: Option<Request>, result: Option<(u64, String, Result<ChartDetail, String>)>, stop: bool }
struct Shared { state: Mutex<State>, wake: Condvar }
pub struct DetailWorker { shared: Arc<Shared>, generation: Arc<AtomicU64>, available: bool }

impl Default for DetailWorker {
    fn default() -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), wake: Condvar::new() });
        let generation = Arc::new(AtomicU64::new(0));
        let worker = shared.clone(); let token = generation.clone();
        let available = std::thread::Builder::new().name("chart-details".into()).spawn(move || loop {
            let request = {
                let mut state = worker.state.lock().unwrap_or_else(|p| p.into_inner());
                while state.pending.is_none() && !state.stop {
                    state = worker.wake.wait(state).unwrap_or_else(|p| p.into_inner());
                }
                if state.stop { return; }
                state.pending.take().unwrap()
            };
            if token.load(Ordering::Acquire) != request.generation { continue; }
            let result = std::panic::catch_unwind(|| load_detail(&request.path, &request.id))
                .unwrap_or_else(|_| Err("Chart preview failed safely; choose another chart or rescan.".into()));
            if token.load(Ordering::Acquire) != request.generation { continue; }
            let mut state = worker.state.lock().unwrap_or_else(|p| p.into_inner());
            if !state.stop { state.result = Some((request.generation, request.id, result)); }
        }).is_ok();
        Self { shared, generation, available }
    }
}

impl DetailWorker {
    pub fn submit(&self, id: String, path: PathBuf) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        state.result = None;
        if self.available { state.pending = Some(Request { generation, id, path }); self.shared.wake.notify_one(); }
        else { state.result = Some((generation, id, Err("Chart preview worker unavailable.".into()))); }
    }
    pub fn poll(&self) -> Option<(String, Result<ChartDetail, String>)> {
        let (generation, id, result) = self.shared.state.lock().unwrap_or_else(|p| p.into_inner()).result.take()?;
        (generation == self.generation.load(Ordering::Acquire)).then_some((id, result))
    }
}
impl Drop for DetailWorker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        state.stop = true; state.pending = None; state.result = None; self.shared.wake.notify_one();
    }
}

pub(crate) fn load_detail(path: &std::path::Path, expected: &str) -> Result<ChartDetail, String> {
    use oztapm_engine::{legacy_beatmap_decoder::LegacyBeatmapDecoder,
        mania_beatmap_converter::ManiaBeatmapConverter, mania_objects::ManiaObject};
    let text = crate::content_safety::read_text(path).map_err(|e| format!("Cannot read chart: {e}"))?;
    if crate::profiles::chart_key_text(&text) != expected { return Err("Chart changed; rescan the library.".into()); }
    let mut decoder = LegacyBeatmapDecoder::new();
    let source = decoder.decode(&text);
    if !decoder.errors().is_empty() { return Err("Chart has decode errors; preview unavailable.".into()); }
    let mut map = ManiaBeatmapConverter::new(&source).convert(&source).map_err(|e| format!("Unsupported chart: {e}"))?;
    map.hit_objects.sort_by(|a, b| a.start_time().total_cmp(&b.start_time()));
    let stars = oztapm_engine::mania_star::star_rating(&map);
    let mut notes: Vec<_> = map.hit_objects.iter().map(|object| match object {
        ManiaObject::Note(note) => PreviewNote { start: note.start_time, end: note.start_time, column: note.column.max(0) as usize },
        ManiaObject::Hold(hold) => PreviewNote { start: hold.start_time, end: hold.end_time(), column: hold.column.max(0) as usize },
    }).collect();
    notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut last: f64 = 0.0;
    let prefix_end: Vec<_> = notes.iter().map(|note| { last = last.max(note.end); last }).collect();
    let first = notes.first().map_or(0.0, |n| n.start);
    Ok(ChartDetail { id: expected.into(), keys: map.total_columns().max(1) as usize, stars,
        hp: f64::from(source.difficulty.drain_rate), middle: (first + last) * 0.5, end: last,
        notes, prefix_end, beatmap: map })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrubbing_freezes_audio_but_moves_the_visual_cursor_and_commits_once() {
        for paused in [false, true] {
            let mut browser = Browser::default();
            browser.paused = paused;
            browser.preview_offset = 5000.0;
            browser.begin_scrub();
            assert!(browser.audio_paused());
            for target in [10_000.0, 1000.0, 55_000.0, 29_000.0] {
                browser.move_scrub(target);
                assert_eq!(browser.scrub_target(), Some(target));
                assert_eq!(browser.visual_time(1.5), target);
                assert_eq!(browser.preview_offset, 5000.0, "no audio seek committed during motion");
            }
            assert_eq!(browser.end_scrub(), Some(29_000.0));
            assert_eq!(browser.preview_offset, 29_000.0);
            assert_eq!(browser.end_scrub(), None, "release/focus-loss cannot commit twice");
            assert_eq!(browser.audio_paused(), paused, "original pause state survives");
        }
        assert_eq!(seek_percent(0.0), 0);
        assert_eq!(seek_percent(770.0), 0);
        assert_eq!(seek_percent(1046.0), 50);
        assert_eq!(seek_percent(1322.0), 100);
        assert_eq!(seek_percent(2000.0), 100);
    }

    #[test]
    fn preview_fades_in_out_and_reverses_without_touching_song_card_animation() {
        let mut browser = Browser::default(); let now = Instant::now();
        browser.set_hover_at(Some((0, 0)), now);
        browser.preview_fade.target(1.0, 0.35, now);
        assert_eq!(browser.preview_fade.value(now), 0.0);
        let middle = now + std::time::Duration::from_millis(175);
        assert!((browser.preview_fade.value(middle) - 0.5).abs() < 0.001);
        browser.preview_fade.target(0.0, 0.35, middle);
        assert!((browser.preview_fade.value(middle) - 0.5).abs() < 0.001);
        assert_eq!(browser.preview_fade.value(middle + std::time::Duration::from_millis(350)), 0.0);
        assert_eq!(browser.slides[&(0, 0)].value(now + std::time::Duration::from_millis(200)), 1.0);
    }
    #[test]
    fn hover_enter_leave_switch_and_mid_animation_reversal_are_continuous() {
        let mut browser = Browser::default();
        let t = Instant::now();
        let ms = |value| t + std::time::Duration::from_millis(value);
        browser.set_hover_at(Some((0, 0)), t);
        assert_eq!(browser.slides[&(0, 0)].value(t), 0.0);
        assert!((browser.slides[&(0, 0)].value(ms(100)) - 0.5).abs() < 0.001);
        assert_eq!(browser.slides[&(0, 0)].value(ms(200)), 1.0);
        browser.set_hover_at(Some((0, 1)), ms(200));
        assert_eq!(browser.slides[&(0, 0)].value(ms(200)), 1.0);
        assert_eq!(browser.slides[&(0, 1)].value(ms(200)), 0.0);
        assert!((browser.slides[&(0, 0)].value(ms(300)) - 0.5).abs() < 0.001);
        assert!((browser.slides[&(0, 1)].value(ms(300)) - 0.5).abs() < 0.001);
        browser.set_hover_at(None, ms(300));
        assert!((browser.slides[&(0, 1)].value(ms(300)) - 0.5).abs() < 0.001);
        assert!(browser.slides[&(0, 1)].value(ms(350)) < 0.5);
        let before = browser.slides[&(0, 1)].value(ms(350));
        browser.set_hover_at(Some((0, 1)), ms(350));
        assert_eq!(browser.slides[&(0, 1)].value(ms(350)), before);
        assert!(browser.slides[&(0, 1)].value(ms(450)) > before);
        browser.set_hover_at(None, ms(600));
        browser.set_hover_at(None, ms(1000));
        assert!(browser.slides.is_empty());
    }

    #[test]
    fn manual_seek_survives_detail_loading_and_can_watch_beyond_old_fifteen_second_loop() {
        let library = Library::load_bundled();
        let map = library.packs.iter().flat_map(|p| &p.difficulties).next().unwrap();
        let mut detail = load_detail(&map.osu_path, &map.map_id).unwrap();
        detail.middle = 60_000.0; detail.end = 150_000.0;
        let mut browser = Browser::default();
        assert_eq!(browser.initial_preview_time(&detail), Some(60_000.0));
        browser.transport_chart = Some(detail.id.clone());
        browser.preview_offset = 110_000.0;
        browser.paused = true;
        assert_eq!(browser.visual_time(1.0), 110_000.0);
        assert_eq!(browser.initial_preview_time(&detail), None);
        assert_eq!(browser.loop_restart(&detail, 110_000.0, false), None);
        assert_eq!(browser.loop_restart(&detail, 10_000.0, false), None);
        assert_eq!(browser.loop_restart(&detail, 150_500.0, false), Some(0.0));
        browser.transport_chart = Some("another-chart".into());
        assert_eq!(browser.initial_preview_time(&detail), Some(60_000.0));
        assert_eq!(browser.loop_restart(&detail, 150_500.0, false), Some(60_000.0));
    }

    #[test]
    fn bundled_preview_matches_chart_identity_metadata_and_sorted_visible_notes() {
        let library = Library::load_bundled();
        let map = library.packs.iter().flat_map(|p| &p.difficulties).next().expect("bundled chart");
        let detail = load_detail(&map.osu_path, &map.map_id).unwrap();
        assert_eq!(detail.id, map.map_id);
        assert_eq!(detail.keys, map.keys);
        assert!((detail.hp - map.hp).abs() < 0.0001);
        assert!((detail.stars - map.stars.unwrap()).abs() < 0.0001);
        assert!(detail.middle >= detail.notes[0].start && detail.middle <= detail.end);
        assert!(detail.notes.windows(2).all(|w| w[0].start <= w[1].start));
        assert!(detail.prefix_end.windows(2).all(|w| w[0] <= w[1]));
        for time in [0.0, detail.middle, detail.end + 500.0] {
            let visible = detail.visible_notes(time, 1800.0);
            for note in &detail.notes {
                if note.end >= time - 120.0 && note.start <= time + 1800.0 {
                    assert!(visible.iter().any(|n| std::ptr::eq(n, note)));
                }
            }
        }
        assert!(load_detail(&map.osu_path, "changed-chart-id").unwrap_err().contains("rescan"));
    }

    #[test]
    fn worker_discards_stale_generations_and_reports_unavailable_worker() {
        let worker = DetailWorker { shared: Arc::new(Shared {
            state: Mutex::new(State::default()), wake: Condvar::new() }),
            generation: Arc::new(AtomicU64::new(0)), available: false };
        worker.submit("old".into(), PathBuf::new());
        worker.submit("latest".into(), PathBuf::new());
        let (id, result) = worker.poll().unwrap();
        assert_eq!(id, "latest");
        assert!(result.unwrap_err().contains("unavailable"));
        assert!(worker.poll().is_none());
        worker.shared.state.lock().unwrap().result = Some((0, "stale".into(), Err("old result".into())));
        assert!(worker.poll().is_none());
    }

    #[test]
    fn long_holds_crossing_the_preview_window_are_not_lost() {
        let detail = ChartDetail { id: "test".into(), keys: 4, stars: 1.0, hp: 5.0,
            middle: 5000.0, end: 10_000.0,
            notes: vec![PreviewNote { start: 0.0, end: 10_000.0, column: 0 },
                PreviewNote { start: 1000.0, end: 1000.0, column: 1 },
                PreviewNote { start: 9000.0, end: 9000.0, column: 2 }],
            prefix_end: vec![10_000.0; 3], beatmap: crate::load_game_source(None, None).unwrap().beatmap };
        assert_eq!(detail.visible_notes(5000.0, 1800.0).len(), 2);
        assert!(detail.visible_notes(11_000.0, 1800.0).is_empty());
    }
    #[test]
    fn fractional_stars_and_single_percent_steps_are_exact() {
        for fraction in [0.25, 0.5, 0.79] {
            assert!((star_fill(3.0 + fraction, 3) - fraction as f32).abs() < 0.0001);
            assert_eq!(star_fill(3.0 + fraction, 2), 1.0);
            assert_eq!(star_fill(3.0 + fraction, 4), 0.0);
        }
        assert_eq!(star_fill(f64::NAN, 0), 0.0);
        assert_eq!(percent_step(0.55, 1), 0.56);
        assert_eq!(percent_step(0.55, -1), 0.54);
        assert_eq!(percent_step(1.0, 1), 1.0);
        assert_eq!(percent_step(0.0, -1), 0.0);
    }
    #[test]
    fn filters_search_and_navigation_do_not_mutate_the_library() {
        let library = Library::load_bundled();
        let total: usize = library.packs.iter().map(|p| p.difficulties.len()).sum();
        let mut browser = Browser::default(); browser.rebuild(&library, (0, 0));
        assert_eq!(browser.rows.len(), total);
        browser.toggle_keys(7); browser.rebuild(&library, (0, 0));
        assert!(browser.rows.iter().all(|&(p, d)| library.difficulty(p, d).unwrap().keys == 7));
        browser.toggle_keys(7); browser.rebuild(&library, (0, 0));
        assert_eq!(browser.rows.len(), total);
        browser.query = "no-such-chart-unique-query".into();
        assert!(browser.rebuild(&library, (0, 0)).is_none());
        assert!(browser.step((0, 0), 1).is_none());
        assert_eq!(library.packs.iter().map(|p| p.difficulties.len()).sum::<usize>(), total);
    }
}
