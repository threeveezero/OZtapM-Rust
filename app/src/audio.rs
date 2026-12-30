//! Map audio playback for the native client.
//!
//! Rodio owns the output stream and decoder; the gameplay clock remains the
//! authoritative map time. On every start/restart the audio source is seeked
//! to the current map time so a map starts in sync with its notes.

use std::fs::File;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

pub struct AudioPlayer {
    stream: MixerDeviceSink,
    player: Option<Player>,
    path: PathBuf,
}

impl AudioPlayer {
    pub fn new(path: PathBuf) -> Result<Self> {
        let stream = DeviceSinkBuilder::open_default_sink()
            .with_context(|| "open the default audio output device")?;
        Ok(Self {
            stream,
            player: None,
            path,
        })
    }

    /// Stop any previous playback and start the map audio at `map_time_ms`.
    pub fn start(&mut self, map_time_ms: f64, rate: f64) -> Result<()> {
        self.player = None;

        let file = File::open(&self.path)
            .with_context(|| format!("open map audio {}", self.path.display()))?;
        let decoder = Decoder::try_from(file)
            .with_context(|| format!("decode map audio {}", self.path.display()))?;
        let player = Player::connect_new(self.stream.mixer());
        player.append(decoder);

        player.pause();
        player.set_speed(rate as f32);
        eprintln!("audio start (build 2): chart {map_time_ms:.0} ms at {rate:.2}x");
        if map_time_ms > 0.0 {
            // Seeking is best-effort: a short/odd mp3 still plays from zero
            // rather than making the whole game fail to launch.
            let _ = player.try_seek(Duration::from_secs_f64(map_time_ms / 1000.0 / rate));
        }
        player.play();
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

    pub fn set_speed(&mut self, rate: f64) {
        if let Some(player) = &self.player {
            player.set_speed(rate as f32);
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        if let Some(player) = &self.player {
            player.set_volume(volume.clamp(0.0, 1.0));
        }
    }

    pub fn current_volume(&self) -> f32 {
        self.player
            .as_ref()
            .map_or(0.0, |player| player.volume().clamp(0.0, 1.0))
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
            .map(|player| player.get_pos().as_secs_f64() * 1000.0)
    }
}
