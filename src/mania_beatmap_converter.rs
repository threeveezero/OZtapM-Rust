//! Native-mania portion of
//! `osu.Game.Rulesets.Mania/Beatmaps/ManiaBeatmapConverter.cs`.
//!
//! The supplied OZtapM beatmaps are native mania (Mode 3). This module ports
//! the native-mania pass-through conversion: circles become notes, holds and
//! native sliders become hold notes, and columns are derived from x using the
//! same divisor/clamp as `LegacyPatternGenerator.GetColumn`.
//!
//! Conversion from other rulesets uses a different set of pattern generators
//! and is deliberately rejected until those generators are ported. Native
//! mania spinners also use `SpinnerPatternGenerator` in C# and are deferred for
//! the same reason.

use crate::beatmap::{Beatmap, Ruleset};
use crate::hit_objects::ConvertHitObjectKind;
use crate::mania_beatmap::{ManiaBeatmap, StageDefinition};
use crate::mania_objects::{ManiaHoldNote, ManiaNote, ManiaNoteKind, ManiaObject};

const MAX_STAGE_KEYS: i32 = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManiaConversionErrorKind {
    UnsupportedSourceRuleset,
    UnsupportedNativeSpinner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManiaConversionError {
    pub kind: ManiaConversionErrorKind,
    pub message: String,
}

impl ManiaConversionError {
    fn unsupported_source_ruleset(ruleset: Ruleset) -> Self {
        Self {
            kind: ManiaConversionErrorKind::UnsupportedSourceRuleset,
            message: format!(
                "conversion from {} to mania is not ported yet",
                ruleset.short_name()
            ),
        }
    }

    fn unsupported_native_spinner() -> Self {
        Self {
            kind: ManiaConversionErrorKind::UnsupportedNativeSpinner,
            message: "native mania spinner conversion is not ported yet".to_owned(),
        }
    }
}

impl std::fmt::Display for ManiaConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ManiaConversionError {}

/// Port of the relevant state of `ManiaBeatmapConverter`.
#[derive(Clone, Copy, Debug)]
pub struct ManiaBeatmapConverter {
    pub target_columns: i32,
    pub dual: bool,
    pub total_columns: i32,
    pub is_for_current_ruleset: bool,
}

impl ManiaBeatmapConverter {
    pub fn new(beatmap: &Beatmap) -> Self {
        let is_for_current_ruleset = beatmap.ruleset == Ruleset::Mania;
        let rounded_circle_size = (beatmap.difficulty.circle_size as f64).round_ties_even();
        let column_count = if is_for_current_ruleset {
            (rounded_circle_size.max(1.0)) as i32
        } else {
            // The full convert-from-other-ruleset column count depends on
            // object counts and density; those conversions are not ported yet.
            (rounded_circle_size.max(1.0)) as i32
        };

        let mut target_columns = column_count;
        let mut dual = false;

        if is_for_current_ruleset && target_columns > MAX_STAGE_KEYS {
            target_columns /= 2;
            dual = true;
        }

        Self {
            target_columns,
            dual,
            total_columns: target_columns * if dual { 2 } else { 1 },
            is_for_current_ruleset,
        }
    }

    /// Port of the native-mania pass-through conversion.
    pub fn convert(&self, beatmap: &Beatmap) -> Result<ManiaBeatmap, ManiaConversionError> {
        if !self.is_for_current_ruleset {
            return Err(ManiaConversionError::unsupported_source_ruleset(
                beatmap.ruleset,
            ));
        }

        let mut hit_objects = Vec::with_capacity(beatmap.hit_objects.len());

        for original in &beatmap.hit_objects {
            let column = get_column(original.position.0, self.total_columns);

            match &original.kind {
                ConvertHitObjectKind::Circle => {
                    hit_objects.push(ManiaObject::Note(ManiaNote::new(
                        original.start_time,
                        column,
                        original.samples.clone(),
                        ManiaNoteKind::Normal,
                    )));
                }
                ConvertHitObjectKind::Hold => {
                    hit_objects.push(ManiaObject::Hold(ManiaHoldNote::new(
                        original.start_time,
                        original.duration,
                        column,
                        original.samples.clone(),
                        None,
                        false,
                    )));
                }
                ConvertHitObjectKind::Slider { node_samples, .. } => {
                    hit_objects.push(ManiaObject::Hold(ManiaHoldNote::new(
                        original.start_time,
                        original.duration,
                        column,
                        original.samples.clone(),
                        Some(node_samples.clone()),
                        true,
                    )));
                }
                ConvertHitObjectKind::Spinner => {
                    return Err(ManiaConversionError::unsupported_native_spinner());
                }
            }
        }

        // WorkingBeatmap applies defaults to converted objects after the
        // ruleset conversion.
        for object in &mut hit_objects {
            object.apply_defaults(&beatmap.control_point_info, &beatmap.difficulty);
        }

        hit_objects.sort_by(|a, b| a.start_time().total_cmp(&b.start_time()));

        let stage_columns = self.target_columns;
        let stage = StageDefinition::new(stage_columns)
            .expect("converted mania stage must have at least one column");

        let mut stages = vec![stage];
        if self.dual {
            stages.push(stage);
        }

        Ok(ManiaBeatmap::from_beatmap(beatmap, stages, hit_objects))
    }
}

fn get_column(position: f32, total_columns: i32) -> i32 {
    if total_columns <= 0 {
        return 0;
    }

    let divisor = 512.0 / total_columns as f32;
    ((position / divisor).floor() as i32).clamp(0, total_columns - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hit_result::HitResult;
    use crate::hit_windows::HitWindows;
    use crate::legacy_beatmap_decoder::LegacyBeatmapDecoder;

    const MANIA_MAP: &str = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 8

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
256,192,1000,1,0,0:0:0:0:
0,192,2000,128,0,3000:0:0:0:0:
"#;

    #[test]
    fn native_mania_notes_and_holds_convert_to_columns() {
        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(MANIA_MAP);
        assert!(decoder.errors().is_empty());

        let converter = ManiaBeatmapConverter::new(&beatmap);
        assert_eq!(converter.target_columns, 4);
        assert_eq!(converter.total_columns, 4);
        assert!(!converter.dual);

        let mania = converter.convert(&beatmap).unwrap();
        assert_eq!(mania.total_columns(), 4);
        assert_eq!(mania.stages.len(), 1);
        assert_eq!(mania.hit_objects.len(), 2);

        let ManiaObject::Note(note) = &mania.hit_objects[0] else {
            panic!("expected note");
        };
        assert_eq!(note.start_time, 1000.0);
        assert_eq!(note.column, 2);
        assert_eq!(note.kind, ManiaNoteKind::Normal);
        assert_eq!(note.hit_windows.window_for(HitResult::Miss), 164.5);
        assert_eq!(note.maximum_judgement_offset(), 164.5);

        let ManiaObject::Hold(hold) = &mania.hit_objects[1] else {
            panic!("expected hold");
        };
        assert_eq!(hold.start_time, 2000.0);
        assert_eq!(hold.duration, 1000.0);
        assert_eq!(hold.end_time(), 3000.0);
        assert_eq!(hold.column, 0);
        assert!(!hold.play_sliding_samples);
        assert_eq!(hold.head.column, 0);
        assert_eq!(hold.tail.start_time, 3000.0);
        assert_eq!(hold.body.duration, 1000.0);
        assert_eq!(hold.tail.maximum_judgement_offset(), 164.5 * 1.5);
    }

    #[test]
    fn native_slider_becomes_a_sliding_hold() {
        let input = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 5
SliderMultiplier: 1.4

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
256,192,1000,2,0,L|356:192,1,100
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);
        assert!(decoder.errors().is_empty());

        let mania = ManiaBeatmapConverter::new(&beatmap)
            .convert(&beatmap)
            .unwrap();
        let ManiaObject::Hold(hold) = &mania.hit_objects[0] else {
            panic!("expected hold");
        };

        assert!(hold.play_sliding_samples);
        assert_eq!(hold.column, 2);
        assert!(hold.duration > 0.0);
        assert_eq!(hold.node_samples.len(), 2);
    }

    #[test]
    fn multi_stage_native_mania_splits_columns_above_ten() {
        let input = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 18
OverallDifficulty: 5

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
256,192,1000,1,0,0:0:0:0:
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);
        let converter = ManiaBeatmapConverter::new(&beatmap);

        assert_eq!(converter.target_columns, 9);
        assert_eq!(converter.total_columns, 18);
        assert!(converter.dual);
    }
}
