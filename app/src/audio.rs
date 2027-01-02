//! Map audio playback for the native client.
//!
//! Rodio owns the output stream and decoder; the gameplay clock remains the
//! authoritative map time. On every start/restart the audio source is seeked
//! to the current map time so a map starts in sync with its notes.

use std::io::{Cursor, Read};
use std::sync::Arc;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};

/// Song/gameplay volume. Menu clicks and the menu theme use EFFECTS_PERCENT.
static MASTER_PERCENT: AtomicU32 = AtomicU32::new(10);
static EFFECTS_PERCENT: AtomicU32 = AtomicU32::new(30);

pub fn set_master_volume(volume: f64) {
    MASTER_PERCENT.store((volume.clamp(0.0, 1.0) * 100.0).round() as u32, Ordering::Relaxed);
}

pub fn set_effects_volume(volume: f64) {
    EFFECTS_PERCENT.store((volume.clamp(0.0, 1.0) * 100.0).round() as u32, Ordering::Relaxed);
}

fn effects_volume() -> f32 {
    EFFECTS_PERCENT.load(Ordering::Relaxed) as f32 / 100.0
}

fn master_volume() -> f32 {
    MASTER_PERCENT.load(Ordering::Relaxed) as f32 / 100.0
}

#[derive(Clone, Copy)]
enum VolumeBus { Song, Menu }
impl VolumeBus {
    fn volume(self) -> f32 {
        self.levels(master_volume(), effects_volume())
    }
    fn levels(self, song: f32, menu: f32) -> f32 {
        match self { Self::Song => song, Self::Menu => menu }
    }
}

/// Keep only compressed theme bytes. Vorbis has no seek support in this build;
/// prepare the next loop's decoder off-thread by discarding its first minute.
/// Pause/resume retains the live decoder; no full-song PCM allocation is needed.
#[derive(Clone)]
pub struct MenuData { bytes: Arc<[u8]>, pub duration_ms: f64 }
pub struct MenuAudio {
    pub data: MenuData,
    source: Decoder<Cursor<Arc<[u8]>>>,
    offset_ms: f64,
}
impl MenuData {
    pub fn load(path: &std::path::Path) -> Result<Self> {
        const LIMIT: u64 = 16 * 1024 * 1024;
        let mut bytes = Vec::new();
        crate::content_safety::open_file(path, LIMIT)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() as u64 <= LIMIT, "menu theme exceeds compressed audio limit");
        let duration_ms = vorbis_duration_ms(&bytes)?;
        Ok(Self { bytes: bytes.into(), duration_ms })
    }

    pub fn prepare(&self, offset_ms: f64) -> Result<MenuAudio> {
        anyhow::ensure!(offset_ms.is_finite() && offset_ms >= 0.0 && offset_ms < self.duration_ms,
            "invalid menu loop position");
        let mut source = Decoder::new(Cursor::new(self.bytes.clone()))?;
        // Count frames explicitly: Vorbis may initially report a zero-length
        // span before its first packet, which skip_duration treats as EOF.
        // This bounded discard runs on the worker, never the output/UI thread.
        let frames = (offset_ms * f64::from(source.sample_rate().get()) / 1000.0).round() as usize;
        let samples = frames * usize::from(source.channels().get());
        anyhow::ensure!(source.by_ref().take(samples).count() == samples, "menu theme ended during loop preparation");
        Ok(MenuAudio { data: self.clone(), source, offset_ms })
    }
}

/// Read granule metadata for a single-stream Vorbis Ogg, not arbitrary containers.
/// Decoder still validates audio; malformed/chained/oversized files fail closed.
fn vorbis_duration_ms(bytes: &[u8]) -> Result<f64> {
    let mut offset = 0;
    let mut serial = None;
    let mut rate = 0;
    let mut last = 0;
    let mut ended = false;
    while offset < bytes.len() {
        anyhow::ensure!(!ended, "chained menu theme is unsupported");
        let header = bytes.get(offset..offset + 27).context("truncated Ogg header")?;
        anyhow::ensure!(&header[..4] == b"OggS" && header[4] == 0, "invalid Ogg page");
        let stream = u32::from_le_bytes(header[14..18].try_into()?);
        anyhow::ensure!(serial.is_none_or(|id| id == stream), "multiplexed menu theme is unsupported");
        let segments = usize::from(header[26]);
        let laces = bytes.get(offset + 27..offset + 27 + segments).context("truncated Ogg lacing")?;
        let size: usize = laces.iter().map(|&size| usize::from(size)).sum();
        let payload_start = offset + 27 + segments;
        let payload = bytes.get(payload_start..payload_start + size).context("truncated Ogg payload")?;
        if serial.is_none() {
            anyhow::ensure!(header[5] & 2 != 0 && payload.len() >= 30 && &payload[..7] == b"\x01vorbis",
                "menu theme must be Vorbis Ogg");
            rate = u32::from_le_bytes(payload[12..16].try_into()?);
            anyhow::ensure!((8000..=192000).contains(&rate) && (1..=8).contains(&payload[11]),
                "menu theme sample format limit");
            serial = Some(stream);
        }
        let granule = u64::from_le_bytes(header[6..14].try_into()?);
        if granule != u64::MAX {
            anyhow::ensure!(granule >= last, "invalid Ogg granule order");
            last = granule;
        }
        ended = header[5] & 4 != 0;
        offset = payload_start + size;
    }
    anyhow::ensure!(ended && rate > 0 && last > 0, "incomplete menu theme");
    let duration = last as f64 * 1000.0 / f64::from(rate);
    anyhow::ensure!(duration <= 20.0 * 60_000.0, "menu theme duration limit");
    Ok(duration)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Hover,
    Select,
    Switch,
    Back,
}

pub struct SoundEffects {
    stream: MixerDeviceSink,
}

impl SoundEffects {
    pub fn new() -> Option<Self> {
        let stream = DeviceSinkBuilder::open_default_sink().ok()?;
        Some(Self { stream })
    }

    pub fn play(&self, sound: Sound) {
        let bytes: &'static [u8] = match sound {
            Sound::Hover => include_bytes!("../assets/sounds/hover.wav"),
            Sound::Select => include_bytes!("../assets/sounds/select.wav"),
            Sound::Switch => include_bytes!("../assets/sounds/switch.wav"),
            Sound::Back => crate::menu_back::WAV,
        };
        match Decoder::new(Cursor::new(bytes)) {
            Ok(source) => self.stream.mixer().add(source.amplify(effects_volume())),
            Err(error) => eprintln!("menu sound failed: {error}"),
        }
    }
}

pub struct AudioPlayer {
    stream: MixerDeviceSink,
    player: Option<Player>,
    path: PathBuf,
    level: f32,
    bus: VolumeBus,
    duration: Option<f64>,
    menu_source: Option<MenuAudio>,
    position_offset: f64,
}

impl AudioPlayer {
    pub fn new(path: PathBuf) -> Result<Self> {
        crate::content_safety::validate_file(&path)?;
        let stream = DeviceSinkBuilder::open_default_sink()
            .with_context(|| "open the default audio output device")?;
        Ok(Self {
            stream,
            player: None,
            path,
            level: 1.0,
            bus: VolumeBus::Song,
            duration: None,
            menu_source: None,
            position_offset: 0.0,
        })
    }

    pub fn new_menu(path: PathBuf, source: MenuAudio) -> Result<Self> {
        let mut player = Self::new(path)?;
        player.bus = VolumeBus::Menu;
        player.duration = Some(source.data.duration_ms);
        player.position_offset = source.offset_ms;
        player.menu_source = Some(source);
        Ok(player)
    }

    pub fn duration_ms(&self) -> Option<f64> { self.duration }

    /// Stop any previous playback and start the map audio at `map_time_ms`.
    pub fn start(&mut self, map_time_ms: f64, rate: f64) -> Result<()> {
        self.start_inner(map_time_ms, rate, false)
    }

    pub fn start_paused(&mut self, map_time_ms: f64, rate: f64) -> Result<()> {
        self.start_inner(map_time_ms, rate, true)
    }

    fn start_inner(&mut self, map_time_ms: f64, rate: f64, paused: bool) -> Result<()> {
        self.player = None;

        let player = Player::connect_new(self.stream.mixer());
        player.pause();
        if let Some(source) = self.menu_source.take() {
            player.append(source.source);
        } else {
            let file = crate::content_safety::open_file(&self.path, 256 * 1024 * 1024)
                .with_context(|| format!("open map audio {}", self.path.display()))?;
            let decoder = Decoder::try_from(file)
                .with_context(|| format!("decode map audio {}", self.path.display()))?;
            self.duration = decoder.total_duration().map(|duration| duration.as_secs_f64() * 1000.0);
            player.append(decoder);
        }

        player.pause();
        player.set_speed(rate as f32);
        eprintln!("audio start (build 2): chart {map_time_ms:.0} ms at {rate:.2}x");
        if map_time_ms > 0.0 {
            // Seeking is best-effort: a short/odd mp3 still plays from zero
            // rather than making the whole game fail to launch.
            let _ = player.try_seek(Duration::from_secs_f64(map_time_ms / 1000.0 / rate));
        }
        player.set_volume(self.level * self.bus.volume());
        if !paused { player.play(); }
        self.player = Some(player);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.player = None;
    }

    pub fn pause(&mut self) {
        if let Some(player) = &self.player {
            player.pause();
        }
    }

    pub fn resume(&mut self) {
        if let Some(player) = &self.player {
            player.play();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.player.as_ref().is_some_and(Player::is_paused)
    }

    /// Seek within this player's source without creating an additional stream.
    /// Unlike gameplay's best-effort start, transport failures are reported.
    pub fn seek_ms(&mut self, time: f64) -> Result<()> {
        anyhow::ensure!(time.is_finite(), "invalid audio position");
        let player = self.player.as_ref().context("no song loaded")?;
        player.try_seek(Duration::from_secs_f64(time.max(0.0) / 1000.0))
            .map_err(|error| anyhow::anyhow!("audio seek unavailable: {error}"))
    }

    pub fn set_speed(&mut self, rate: f64) {
        if let Some(player) = &self.player {
            player.set_speed(rate as f32);
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.level = volume.clamp(0.0, 1.0);
        if let Some(player) = &self.player {
            player.set_volume(self.level * self.bus.volume());
        }
    }

    pub fn current_volume(&self) -> f32 {
        self.player.as_ref().map_or(0.0, |_| self.level)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Whether a song is loaded and has not reached its end.
    pub fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(|player| !player.empty())
    }

    /// Keep the game clock authoritative when the rate changes mid-play.
    pub fn resync(&mut self, map_time_ms: f64) {
        if let Some(player) = &self.player {
            let _ = player.try_seek(Duration::from_secs_f64((map_time_ms / 1000.0).max(0.0)));
        }
    }

    #[allow(dead_code)]
    pub fn position_ms(&self) -> Option<f64> {
        self.player
            .as_ref()
            .map(|player| player.get_pos().as_secs_f64() * 1000.0 + self.position_offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_volume_routes_theme_and_clicks_independently_of_song_volume() {
        assert_eq!(VolumeBus::Menu.levels(0.0, 0.79), 0.79);
        assert_eq!(VolumeBus::Menu.levels(1.0, 0.0), 0.0);
        assert_eq!(VolumeBus::Song.levels(0.29, 0.79), 0.29);
        assert_eq!(VolumeBus::Song.levels(0.0, 1.0), 0.0);
    }

    #[test]
    fn bundled_theme_stream_prepares_at_one_minute_without_full_song_pcm_or_a_device() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sounds/menu_theme.ogg");
        let data = MenuData::load(&path).unwrap();
        assert_eq!(data.duration_ms, 600_000.0);
        assert!(data.bytes.len() < 5 * 1024 * 1024);
        let mut next = data.prepare(60_000.0).unwrap();
        assert_eq!(next.offset_ms, 60_000.0);
        assert!(Arc::ptr_eq(&data.bytes, &next.data.bytes));
        let actual: Vec<_> = next.source.by_ref().take(2048).collect();
        assert_eq!(actual.len(), 2048);
        let mut beginning = data.prepare(0.0).unwrap();
        assert!(beginning.source.by_ref().take(2048).collect::<Vec<_>>() != actual,
            "the loop starts at 1:00, not the beginning");
        assert!(data.prepare(f64::NAN).is_err());
        assert!(data.prepare(data.duration_ms).is_err());
    }

    #[test]
    fn ogg_metadata_rejects_truncation_chaining_and_bad_durations() {
        let bytes = include_bytes!("../assets/sounds/menu_theme.ogg");
        for length in [0, 26, 27, 100, bytes.len() - 1] {
            assert!(vorbis_duration_ms(&bytes[..length]).is_err());
        }
        let mut extra = bytes.to_vec(); extra.extend_from_slice(b"OggS");
        assert!(vorbis_duration_ms(&extra).is_err());
        let mut invalid = bytes.to_vec(); invalid[28..35].fill(0);
        assert!(vorbis_duration_ms(&invalid).is_err());
    }
}
