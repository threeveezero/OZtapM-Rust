//! Port of the legacy hit-object data produced by
//! `ConvertHitObjectParser` (`ConvertHitObject`, `ConvertHitCircle`,
//! `ConvertSpinner`, and the hold object from `ConvertHold`).
//!
//! Slider-specific fields and geometry are intentionally not represented here
//! yet; the slider branch is the next portion of the parser to port.

use crate::hit_samples::HitSampleInfo;
use crate::slider_path::SliderPath;

/// Port of `LegacyHitObjectType` flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct LegacyHitObjectType(pub i32);

impl LegacyHitObjectType {
    pub const CIRCLE: Self = Self(1);
    pub const SLIDER: Self = Self(2);
    pub const NEW_COMBO: Self = Self(4);
    pub const SPINNER: Self = Self(8);
    pub const COMBO_OFFSET: Self = Self((1 << 4) | (1 << 5) | (1 << 6));
    pub const HOLD: Self = Self(1 << 7);

    pub fn from_bits(value: i32) -> Self {
        Self(value)
    }

    pub fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn combo_offset_bits(self) -> i32 {
        self.0 & Self::COMBO_OFFSET.0
    }
}

/// The object kinds produced by the legacy parser.
#[derive(Clone, Debug, PartialEq)]
pub enum ConvertHitObjectKind {
    Circle,
    Spinner,
    Hold,
    Slider {
        path: SliderPath,
        repeat_count: i32,
        node_samples: Vec<Vec<HitSampleInfo>>,
        /// Applied from `IHasSliderVelocity`/`ConvertSlider.ApplyDefaultsToSelf`.
        velocity: f64,
        slider_velocity_multiplier: f64,
        generate_ticks: bool,
    },
}

/// Port of `ConvertHitObject` (the common parsed form used before ruleset
/// conversion).
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertHitObject {
    pub start_time: f64,
    /// Mirrors the duration/EndTime of the concrete legacy object. Slider
    /// duration is filled after control-point defaults are applied.
    pub duration: f64,
    pub position: (f32, f32),
    pub new_combo: bool,
    pub combo_offset: i32,
    pub legacy_type: LegacyHitObjectType,
    pub kind: ConvertHitObjectKind,
    pub samples: Vec<HitSampleInfo>,
    /// Port of `HitObject.Kiai`, set during default application.
    pub kiai: bool,
}

impl ConvertHitObject {
    pub fn end_time(&self) -> f64 {
        self.start_time + self.duration
    }

    pub fn is_spinner(&self) -> bool {
        matches!(self.kind, ConvertHitObjectKind::Spinner)
    }

    pub fn is_slider(&self) -> bool {
        matches!(self.kind, ConvertHitObjectKind::Slider { .. })
    }
}
