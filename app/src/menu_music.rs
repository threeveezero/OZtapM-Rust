//! Persistent, mutually exclusive menu-theme playback. Only local supplied audio
//! is used; selecting a chart never destroys the theme's paused cursor.
use std::path::Path;
use std::time::Instant;
use crate::audio::{AudioPlayer, MenuAudio, MenuData};

#[derive(Default)]
pub struct Fade { from: f32, to: f32, since: Option<Instant>, seconds: f32 }
impl Fade {
    pub fn value(&self, now: Instant) -> f32 {
        let t = self.since.map_or(1.0, |since|
            (now.saturating_duration_since(since).as_secs_f32() / self.seconds.max(0.001)).clamp(0.0, 1.0));
        self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t)
    }
    pub fn target(&mut self, value: f32, seconds: f32, now: Instant) {
        if self.to != value {
            self.from = self.value(now); self.to = value;
            self.since = Some(now); self.seconds = seconds;
        }
    }
    pub fn reset(&mut self) { *self = Self::default(); }
}

pub fn theme_allowed(in_menu: bool, selected: bool, paused_or_stopped: bool,
    song_audible: bool, scrubbing: bool) -> bool {
    in_menu && !song_audible && !scrubbing && (!selected || paused_or_stopped)
}

const LOOP_FADE_MS: f64 = 1200.0;
fn loop_position(duration: Option<f64>) -> f64 {
    // A file shorter than 1:00 cannot seek to 1:00; only that case falls back.
    if duration.is_some_and(|ms| ms <= 60_000.0 + LOOP_FADE_MS) { 0.0 } else { 60_000.0 }
}

#[derive(Default)]
pub struct MenuTheme {
    current: Option<AudioPlayer>,
    outgoing: Option<AudioPlayer>,
    crossfade: Option<Instant>,
    gain: Fade,
    active: bool,
    attempted: bool,
    data: Option<MenuData>,
    ready: Option<MenuAudio>,
    loading: Option<std::sync::mpsc::Receiver<Result<MenuAudio, String>>>,
    prepare_failed: bool,
    path: Option<std::path::PathBuf>,
}
impl MenuTheme {
    pub fn needs_path(&self) -> bool { !self.attempted }
    /// Song playback is immediate: silence and pause both theme cursors first.
    pub fn suspend(&mut self) {
        for player in [&mut self.current, &mut self.outgoing].into_iter().flatten() {
            player.set_volume(0.0); player.pause();
        }
        // Keep the incoming cursor on interruption; never rewind to zero.
        self.outgoing = None; self.crossfade = None;
        self.active = false; self.gain.reset();
    }

    pub fn update(&mut self, allowed: bool, path: Option<&Path>, now: Instant) {
        if !allowed { self.suspend(); return; }
        if self.current.is_none() && !self.attempted {
            self.attempted = true;
            if let Some(path) = path {
                self.path = Some(path.to_owned());
                let path = path.to_owned();
                let (send, receive) = std::sync::mpsc::sync_channel(1);
                match std::thread::Builder::new().name("menu-theme-decode".into()).spawn(move || {
                    let result = MenuData::load(&path).and_then(|data| data.prepare(0.0))
                        .map_err(|error| error.to_string());
                    let _ = send.send(result);
                }) {
                    Ok(_) => self.loading = Some(receive),
                    Err(error) => { eprintln!("menu theme worker unavailable: {error}"); self.prepare_failed = true; }
                }
            }
        }
        if let Some(receive) = &self.loading {
            match receive.try_recv() {
                Ok(Ok(source)) => {
                    self.loading = None;
                    self.data = Some(source.data.clone());
                    if self.current.is_none() {
                        let path = self.path.as_ref().unwrap().clone();
                        self.current = AudioPlayer::new_menu(path, source).and_then(|mut player| {
                            player.set_volume(0.0); player.start(0.0, 1.0)?; Ok(player)
                        }).map_err(|error| eprintln!("menu theme unavailable: {error}")).ok();
                        self.active = false;
                    } else { self.ready = Some(source); }
                }
                Ok(Err(error)) => {
                    eprintln!("menu theme decode unavailable: {error}");
                    self.loading = None; self.prepare_failed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.loading = None; self.prepare_failed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {},
            }
        }
        if self.current.is_none() { return; }
        // Prepare at most one upcoming loop. Only the first minute is decoded
        // and discarded; the remaining nine minutes stream during playback.
        if self.ready.is_none() && self.loading.is_none() && !self.prepare_failed {
            if let Some(data) = self.data.clone() {
                let (send, receive) = std::sync::mpsc::sync_channel(1);
                match std::thread::Builder::new().name("menu-theme-loop".into()).spawn(move || {
                    let result = data.prepare(loop_position(Some(data.duration_ms)))
                        .map_err(|error| error.to_string());
                    let _ = send.send(result);
                }) {
                    Ok(_) => self.loading = Some(receive),
                    Err(error) => { eprintln!("menu loop worker unavailable: {error}"); self.prepare_failed = true; }
                }
            }
        }
        if !self.active {
            if let Some(player) = &mut self.current { player.resume(); }
            self.active = true;
            self.gain.target(1.0, 0.65, now);
        }
        let Some(current) = &self.current else { return; };
        let ended = !current.is_playing();
        let remaining = current.duration_ms().zip(current.position_ms()).map(|(end, pos)| end - pos);
        if self.outgoing.is_none() && self.ready.is_some()
            && (ended || remaining.is_some_and(|ms| ms <= LOOP_FADE_MS)) {
            let path = current.path().to_owned();
            let next = AudioPlayer::new_menu(path, self.ready.take().unwrap()).and_then(|mut next| {
                next.set_volume(0.0); next.start(0.0, 1.0)?; Ok(next)
            });
            match next {
                Ok(next) => {
                    self.outgoing = self.current.replace(next);
                    self.crossfade = Some(now);
                }
                Err(error) => {
                    eprintln!("menu-theme loop unavailable: {error}");
                    self.suspend(); self.current = None;
                    return;
                }
            }
        }
        let gain = self.gain.value(now);
        let mix = self.crossfade.map_or(1.0, |since| {
            let t = (now.saturating_duration_since(since).as_secs_f32() / 1.2).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        if let Some(player) = &mut self.current { player.set_volume(gain * mix); }
        if let Some(player) = &mut self.outgoing { player.set_volume(gain * (1.0 - mix)); }
        if mix >= 1.0 { self.outgoing = None; self.crossfade = None; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn theme_is_only_for_boot_or_pause_stop_never_song_playback_scrubbing_or_gameplay() {
        assert!(theme_allowed(true, false, false, false, false));
        assert!(!theme_allowed(true, true, false, false, false));
        assert!(theme_allowed(true, true, true, false, false));
        for selected in [false, true] { for paused in [false, true] {
            assert!(!theme_allowed(true, selected, paused, true, false));
            assert!(!theme_allowed(true, selected, paused, false, true));
            assert!(!theme_allowed(false, selected, paused, false, false));
        } }
    }
    #[test]
    fn theme_loops_at_one_minute_and_only_short_files_fall_back_to_zero() {
        assert_eq!(loop_position(Some(180_000.0)), 60_000.0);
        assert_eq!(loop_position(None), 60_000.0);
        assert_eq!(loop_position(Some(30_000.0)), 0.0);
    }
    #[test]
    fn fades_reverse_from_current_opacity_and_are_time_not_frame_based() {
        let now = Instant::now(); let mut fade = Fade::default();
        fade.target(1.0, 0.4, now);
        let middle = now + Duration::from_millis(200);
        assert!((fade.value(middle) - 0.5).abs() < 0.001);
        fade.target(0.0, 0.4, middle);
        assert!((fade.value(middle) - 0.5).abs() < 0.001);
        assert!(fade.value(middle + Duration::from_millis(100)) < 0.5);
        assert_eq!(fade.value(middle + Duration::from_millis(400)), 0.0);
        fade.reset(); assert_eq!(fade.value(now), 0.0);
    }
}
