//! Ports of `ManiaBeatmap.cs` and `StageDefinition.cs`.

use crate::beatmap::{
    Beatmap, BeatmapDifficulty, BeatmapMetadata, BreakPeriod, CountdownType, Ruleset,
};
use crate::control_points::ControlPointInfo;
use crate::mania_objects::ManiaObject;

/// Port of `StageDefinition`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageDefinition {
    pub columns: i32,
}

impl StageDefinition {
    pub fn new(columns: i32) -> Option<Self> {
        if columns < 1 {
            None
        } else {
            Some(Self { columns })
        }
    }

    pub fn is_special_column(&self, column: i32) -> bool {
        self.columns % 2 == 1 && column == self.columns / 2
    }
}

/// Port of `ManiaBeatmap`.
#[derive(Clone, Debug)]
pub struct ManiaBeatmap {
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
    pub stages: Vec<StageDefinition>,
    pub hit_objects: Vec<ManiaObject>,
}

impl ManiaBeatmap {
    /// Mirrors the properties copied by `BeatmapConverter.ConvertBeatmap`.
    pub fn from_beatmap(
        beatmap: &Beatmap,
        stages: Vec<StageDefinition>,
        hit_objects: Vec<ManiaObject>,
    ) -> Self {
        Self {
            format_version: beatmap.format_version,
            ruleset: Ruleset::Mania,
            metadata: beatmap.metadata.clone(),
            difficulty: beatmap.difficulty,
            audio_lead_in: beatmap.audio_lead_in,
            stack_leniency: beatmap.stack_leniency,
            letterbox_in_breaks: beatmap.letterbox_in_breaks,
            special_style: beatmap.special_style,
            widescreen_storyboard: beatmap.widescreen_storyboard,
            epilepsy_warning: beatmap.epilepsy_warning,
            samples_match_playback_rate: beatmap.samples_match_playback_rate,
            countdown: beatmap.countdown,
            countdown_offset: beatmap.countdown_offset,
            control_point_info: beatmap.control_point_info.clone(),
            breaks: beatmap.breaks.clone(),
            stages,
            hit_objects,
        }
    }

    pub fn total_columns(&self) -> i32 {
        self.stages.iter().map(|stage| stage.columns).sum()
    }

    pub fn get_stage_for_column_index(&self, mut column: i32) -> Option<&StageDefinition> {
        for stage in &self.stages {
            if column < stage.columns {
                return Some(stage);
            }

            column -= stage.columns;
        }

        None
    }
}
