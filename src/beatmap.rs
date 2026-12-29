//! Core beatmap model used by the legacy decoder and rulesets.
//!
//! Mirrors the parts of `osu.Game/Beatmaps/Beatmap.cs`,
//! `BeatmapDifficulty.cs`, `BeatmapMetadata.cs`, and the legacy enums that the
//! gameplay engine needs. Rule-independent hit-object data is stored as raw
//! lines until the hit-object layer is ported.

use crate::control_points::ControlPointInfo;
use crate::hit_objects::ConvertHitObject;

/// Ruleset identifier as stored in the `.osu` `Mode` field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(i32)]
pub enum Ruleset {
    Osu = 0,
    Taiko = 1,
    Catch = 2,
    Mania = 3,
}

impl Ruleset {
    pub fn from_online_id(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Osu),
            1 => Some(Self::Taiko),
            2 => Some(Self::Catch),
            3 => Some(Self::Mania),
            _ => None,
        }
    }

    pub fn online_id(self) -> i32 {
        self as i32
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Osu => "osu",
            Self::Taiko => "taiko",
            Self::Catch => "fruits",
            Self::Mania => "mania",
        }
    }
}

impl Default for Ruleset {
    fn default() -> Self {
        Self::Osu
    }
}

/// Port of `CountdownType`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(i32)]
pub enum CountdownType {
    None = 0,
    Normal = 1,
    HalfSpeed = 2,
    DoubleSpeed = 3,
}

impl CountdownType {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Normal),
            2 => Some(Self::HalfSpeed),
            3 => Some(Self::DoubleSpeed),
            _ => None,
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "normal" => Some(Self::Normal),
            "halfspeed" | "half" => Some(Self::HalfSpeed),
            "doublespeed" | "double" => Some(Self::DoubleSpeed),
            other => other.parse::<i32>().ok().and_then(Self::from_i32),
        }
    }
}

impl Default for CountdownType {
    fn default() -> Self {
        Self::None
    }
}

/// Port of `LegacySampleBank`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(i32)]
pub enum LegacySampleBank {
    None = 0,
    Normal = 1,
    Soft = 2,
    Drum = 3,
}

impl LegacySampleBank {
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Normal),
            2 => Some(Self::Soft),
            3 => Some(Self::Drum),
            _ => None,
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "normal" => Some(Self::Normal),
            "soft" => Some(Self::Soft),
            "drum" => Some(Self::Drum),
            other => other.parse::<i32>().ok().and_then(Self::from_i32),
        }
    }

    /// Port of the sample-bank-to-string mapping in the timing-point parser.
    pub fn sample_bank_name(self) -> &'static str {
        match self {
            Self::None | Self::Normal => "normal",
            Self::Soft => "soft",
            Self::Drum => "drum",
        }
    }
}

impl Default for LegacySampleBank {
    fn default() -> Self {
        Self::None
    }
}

/// Beatmap metadata written by `[General]`, `[Metadata]`, and `[Events]`.
#[derive(Clone, Debug, PartialEq)]
pub struct BeatmapMetadata {
    pub title: String,
    pub title_unicode: String,
    pub artist: String,
    pub artist_unicode: String,
    pub creator: String,
    pub version: String,
    pub source: String,
    pub tags: String,
    pub beatmap_id: i32,
    pub beatmap_set_id: i32,
    pub preview_time: i32,
    pub audio_file: String,
    pub background_file: String,
}

impl Default for BeatmapMetadata {
    fn default() -> Self {
        Self {
            title: "Unknown".to_owned(),
            title_unicode: String::new(),
            artist: "Unknown".to_owned(),
            artist_unicode: String::new(),
            creator: "Unknown Creator".to_owned(),
            version: "Normal".to_owned(),
            source: String::new(),
            tags: String::new(),
            beatmap_id: 0,
            beatmap_set_id: 0,
            preview_time: -1,
            audio_file: String::new(),
            background_file: String::new(),
        }
    }
}

/// Port of `BeatmapDifficulty`.
///
/// The four difficulty ratings are `f32`, matching the C# model. The slider
/// values are `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatmapDifficulty {
    pub drain_rate: f32,
    pub circle_size: f32,
    pub overall_difficulty: f32,
    pub approach_rate: f32,
    pub slider_multiplier: f64,
    pub slider_tick_rate: f64,
}

impl Default for BeatmapDifficulty {
    fn default() -> Self {
        Self {
            drain_rate: 5.0,
            circle_size: 5.0,
            overall_difficulty: 5.0,
            approach_rate: 5.0,
            slider_multiplier: 1.4,
            slider_tick_rate: 1.0,
        }
    }
}

/// A break period from `[Events]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreakPeriod {
    pub start: f64,
    pub end: f64,
}

impl BreakPeriod {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }

    pub fn duration(&self) -> f64 {
        self.end - self.start
    }
}

/// The legacy-decoded beatmap.
#[derive(Clone, Debug)]
pub struct Beatmap {
    pub format_version: i32,
    pub ruleset: Ruleset,
    pub metadata: BeatmapMetadata,
    pub difficulty: BeatmapDifficulty,
    pub audio_lead_in: i32,
    pub stack_leniency: f32,
    pub letterbox_in_breaks: bool,
    pub special_style: bool,
    pub widescreen_storyboard: bool,
    pub epilepsy_warning: bool,
    pub samples_match_playback_rate: bool,
    pub countdown: CountdownType,
    pub countdown_offset: i32,
    pub control_point_info: ControlPointInfo,
    pub breaks: Vec<BreakPeriod>,
    /// Raw `[HitObjects]` lines retained for diagnostics and lossless fallback.
    pub hit_object_lines: Vec<String>,
    /// Parsed legacy hit objects after default/sample application.
    pub hit_objects: Vec<ConvertHitObject>,
}

impl Default for Beatmap {
    fn default() -> Self {
        Self {
            format_version: 14,
            ruleset: Ruleset::Osu,
            metadata: BeatmapMetadata::default(),
            difficulty: BeatmapDifficulty::default(),
            audio_lead_in: 0,
            stack_leniency: 0.7,
            letterbox_in_breaks: false,
            special_style: false,
            // `ApplyLegacyDefaults` resets this to false for legacy files.
            widescreen_storyboard: false,
            epilepsy_warning: false,
            samples_match_playback_rate: false,
            countdown: CountdownType::None,
            countdown_offset: 0,
            control_point_info: ControlPointInfo::default(),
            breaks: Vec::new(),
            hit_object_lines: Vec::new(),
            hit_objects: Vec::new(),
        }
    }
}
