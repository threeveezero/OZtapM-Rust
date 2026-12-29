//! Ports of the OZtapM control-point model and lookups.
//!
//! Sources:
//! - `osu.Game/Beatmaps/ControlPoints/ControlPointInfo.cs`
//! - `osu.Game/Beatmaps/Legacy/LegacyControlPointInfo.cs`
//! - `osu.Game/Beatmaps/ControlPoints/*ControlPoint.cs`
//! - `osu.Game/Beatmaps/Timing/TimeSignature.cs`

/// A legacy time signature. The C# model only stores the numerator; the lower
/// numeral is always 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    pub numerator: i32,
}

impl TimeSignature {
    pub const SIMPLE_TRIPLE: Self = Self { numerator: 3 };
    pub const SIMPLE_QUADRUPLE: Self = Self { numerator: 4 };

    /// Mirrors `new TimeSignature(int)`, which rejects non-positive numerators.
    pub fn new(numerator: i32) -> Option<Self> {
        if numerator <= 0 {
            None
        } else {
            Some(Self { numerator })
        }
    }
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::SIMPLE_QUADRUPLE
    }
}

/// A timing (uninherited) control point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimingControlPoint {
    pub time: f64,
    pub beat_length: f64,
    pub time_signature: TimeSignature,
    pub omit_first_bar_line: bool,
}

impl Default for TimingControlPoint {
    fn default() -> Self {
        Self {
            time: 0.0,
            // `TimingControlPoint.DEFAULT` uses 60000 / 60.
            beat_length: 60000.0 / 60.0,
            time_signature: TimeSignature::SIMPLE_QUADRUPLE,
            omit_first_bar_line: false,
        }
    }
}

impl TimingControlPoint {
    pub fn new(time: f64, beat_length: f64) -> Self {
        Self {
            time,
            beat_length,
            ..Self::default()
        }
    }

    pub fn bpm(&self) -> f64 {
        60000.0 / self.beat_length
    }
}

/// A difficulty (inherited) control point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DifficultyControlPoint {
    pub time: f64,
    pub slider_velocity: f64,
    pub generate_ticks: bool,
}

impl Default for DifficultyControlPoint {
    fn default() -> Self {
        Self {
            time: 0.0,
            slider_velocity: 1.0,
            generate_ticks: true,
        }
    }
}

impl DifficultyControlPoint {
    pub fn is_redundant(&self, existing: &Self) -> bool {
        self.generate_ticks == existing.generate_ticks
            && self.slider_velocity == existing.slider_velocity
    }
}

/// An effect control point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectControlPoint {
    pub time: f64,
    pub scroll_speed: f64,
    pub kiai_mode: bool,
}

impl Default for EffectControlPoint {
    fn default() -> Self {
        Self {
            time: 0.0,
            scroll_speed: 1.0,
            kiai_mode: false,
        }
    }
}

impl EffectControlPoint {
    pub fn is_redundant(&self, existing: &Self) -> bool {
        self.kiai_mode == existing.kiai_mode && self.scroll_speed == existing.scroll_speed
    }
}

/// A legacy sample control point. `custom_sample_bank` corresponds to
/// `LegacySampleControlPoint.CustomSampleBank`.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleControlPoint {
    pub time: f64,
    pub sample_bank: String,
    pub sample_volume: i32,
    pub custom_sample_bank: i32,
}

impl Default for SampleControlPoint {
    fn default() -> Self {
        Self {
            time: 0.0,
            sample_bank: "normal".to_owned(),
            sample_volume: 100,
            custom_sample_bank: 0,
        }
    }
}

impl SampleControlPoint {
    pub fn is_redundant(&self, existing: &Self) -> bool {
        self.sample_bank == existing.sample_bank
            && self.sample_volume == existing.sample_volume
            && self.custom_sample_bank == existing.custom_sample_bank
    }
}

/// Sorted control points for one beatmap.
///
/// The C# implementation stores control points in groups and separates timing
/// and effect points into sorted lists. The Rust port stores one sorted vector
/// per point type and reproduces the legacy lookup fallbacks and redundancy
/// checks.
#[derive(Clone, Debug, Default)]
pub struct ControlPointInfo {
    timing_points: Vec<TimingControlPoint>,
    difficulty_points: Vec<DifficultyControlPoint>,
    effect_points: Vec<EffectControlPoint>,
    sample_points: Vec<SampleControlPoint>,
}

impl ControlPointInfo {
    pub fn timing_points(&self) -> &[TimingControlPoint] {
        &self.timing_points
    }

    pub fn difficulty_points(&self) -> &[DifficultyControlPoint] {
        &self.difficulty_points
    }

    pub fn effect_points(&self) -> &[EffectControlPoint] {
        &self.effect_points
    }

    pub fn sample_points(&self) -> &[SampleControlPoint] {
        &self.sample_points
    }

    /// Port of `TimingPointAt`. Falls back to the first point when the query is
    /// before all points, or the static default when there are no points.
    pub fn timing_point_at(&self, time: f64) -> TimingControlPoint {
        binary_search_rightmost(&self.timing_points, time, |p| p.time)
            .map(|index| self.timing_points[index])
            .unwrap_or_else(|| {
                self.timing_points
                    .first()
                    .copied()
                    .unwrap_or_else(TimingControlPoint::default)
            })
    }

    /// Port of `EffectPointAt`. Falls back to `EffectControlPoint.DEFAULT`.
    pub fn effect_point_at(&self, time: f64) -> EffectControlPoint {
        binary_search_rightmost(&self.effect_points, time, |p| p.time)
            .map(|index| self.effect_points[index])
            .unwrap_or_default()
    }

    /// Port of `DifficultyPointAt`. Falls back to `DifficultyControlPoint.DEFAULT`.
    pub fn difficulty_point_at(&self, time: f64) -> DifficultyControlPoint {
        binary_search_rightmost(&self.difficulty_points, time, |p| p.time)
            .map(|index| self.difficulty_points[index])
            .unwrap_or_default()
    }

    /// Port of `SamplePointAt`. Falls back to the first sample point when the
    /// query is before all points, or the static default when there are no points.
    pub fn sample_point_at(&self, time: f64) -> SampleControlPoint {
        binary_search_rightmost(&self.sample_points, time, |p| p.time)
            .map(|index| self.sample_points[index].clone())
            .unwrap_or_else(|| {
                self.sample_points
                    .first()
                    .cloned()
                    .unwrap_or_else(SampleControlPoint::default)
            })
    }

    fn exact_sample_point_index(&self, time: f64) -> Option<usize> {
        self.sample_points
            .binary_search_by(|p| p.time.total_cmp(&time))
            .ok()
    }

    /// Port of `ControlPointInfo.Add` for a timing point.
    ///
    /// Timing points are never redundant and replace any timing point at the
    /// same timestamp.
    pub fn add_timing(&mut self, point: TimingControlPoint) {
        replace_or_insert_in(&mut self.timing_points, point.time, point, |p| p.time);
    }

    /// Port of `LegacyControlPointInfo.CheckAlreadyExisting` + group insertion
    /// for a difficulty point.
    pub fn add_difficulty(&mut self, point: DifficultyControlPoint) {
        let active = self.difficulty_point_at(point.time);

        if point.is_redundant(&active) {
            return;
        }

        replace_or_insert_in(&mut self.difficulty_points, point.time, point, |p| p.time);
    }

    /// Port of `ControlPointInfo.CheckAlreadyExisting` + group insertion for an
    /// effect point.
    pub fn add_effect(&mut self, point: EffectControlPoint) {
        let active = self.effect_point_at(point.time);

        if point.is_redundant(&active) {
            return;
        }

        replace_or_insert_in(&mut self.effect_points, point.time, point, |p| p.time);
    }

    /// Port of the exact-time redundancy check in
    /// `LegacyControlPointInfo.CheckAlreadyExisting` for sample points.
    pub fn add_sample(&mut self, point: SampleControlPoint) {
        if let Some(index) = self.exact_sample_point_index(point.time) {
            if point.is_redundant(&self.sample_points[index]) {
                return;
            }
        }

        replace_or_insert_in(&mut self.sample_points, point.time, point, |p| p.time);
    }
}

fn replace_or_insert_in<T>(points: &mut Vec<T>, time: f64, value: T, get_time: impl Fn(&T) -> f64) {
    match points.binary_search_by(|p| get_time(p).total_cmp(&time)) {
        Ok(index) => points[index] = value,
        Err(index) => points.insert(index, value),
    }
}

/// Rightmost point whose time is <= query, mirroring
/// `ControlPointInfo.BinarySearch` with `EqualitySelection.Rightmost`.
fn binary_search_rightmost<T>(
    points: &[T],
    time: f64,
    get_time: impl Fn(&T) -> f64,
) -> Option<usize> {
    let index = points.partition_point(|p| get_time(p) <= time);

    if index == 0 {
        None
    } else {
        Some(index - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_signature_matches_the_csharp_constructor_rules() {
        assert_eq!(TimeSignature::default(), TimeSignature::SIMPLE_QUADRUPLE);
        assert_eq!(TimeSignature::new(3), Some(TimeSignature::SIMPLE_TRIPLE));
        assert_eq!(TimeSignature::new(0), None);
        assert_eq!(TimeSignature::new(-1), None);
    }

    #[test]
    fn timing_lookup_uses_the_rightmost_point_and_falls_back_correctly() {
        let mut points = ControlPointInfo::default();
        points.add_timing(TimingControlPoint::new(1000.0, 500.0));
        points.add_timing(TimingControlPoint::new(2000.0, 250.0));

        assert_eq!(points.timing_point_at(0.0).beat_length, 500.0);
        assert_eq!(points.timing_point_at(1500.0).beat_length, 500.0);
        assert_eq!(points.timing_point_at(2000.0).beat_length, 250.0);
    }

    #[test]
    fn empty_timing_lookup_returns_the_static_default() {
        let points = ControlPointInfo::default();
        assert_eq!(
            points.timing_point_at(1234.0),
            TimingControlPoint::default()
        );
        assert_eq!(points.timing_point_at(1234.0).beat_length, 1000.0);
    }

    #[test]
    fn difficulty_points_skip_redundant_values_and_replace_at_same_time() {
        let mut points = ControlPointInfo::default();

        // Default SV, redundant with the static default.
        points.add_difficulty(DifficultyControlPoint {
            time: 1000.0,
            ..Default::default()
        });
        assert!(points.difficulty_points().is_empty());

        points.add_difficulty(DifficultyControlPoint {
            time: 1000.0,
            slider_velocity: 2.0,
            generate_ticks: true,
        });
        assert_eq!(points.difficulty_points().len(), 1);

        // Redundant with the active point.
        points.add_difficulty(DifficultyControlPoint {
            time: 2000.0,
            slider_velocity: 2.0,
            generate_ticks: true,
        });
        assert_eq!(points.difficulty_points().len(), 1);

        // Same time replacement.
        points.add_difficulty(DifficultyControlPoint {
            time: 1000.0,
            slider_velocity: 3.0,
            generate_ticks: false,
        });
        assert_eq!(points.difficulty_points().len(), 1);
        assert_eq!(points.difficulty_point_at(1000.0).slider_velocity, 3.0);
        assert!(!points.difficulty_point_at(1000.0).generate_ticks);
    }

    #[test]
    fn sample_points_use_exact_time_redundancy() {
        let mut points = ControlPointInfo::default();

        points.add_sample(SampleControlPoint {
            time: 1000.0,
            ..Default::default()
        });
        assert_eq!(points.sample_points().len(), 1);

        // Same values at a later time are still added (unlike effect/difficulty).
        points.add_sample(SampleControlPoint {
            time: 2000.0,
            ..Default::default()
        });
        assert_eq!(points.sample_points().len(), 2);

        // Same timestamp and values is skipped.
        points.add_sample(SampleControlPoint {
            time: 2000.0,
            ..Default::default()
        });
        assert_eq!(points.sample_points().len(), 2);
    }
}
