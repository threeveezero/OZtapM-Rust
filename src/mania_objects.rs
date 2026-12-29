//! Ports of `osu.Game.Rulesets.Mania/Objects`:
//! `ManiaHitObject`, `Note`, `HoldNote`, `HeadNote`, `TailNote`, and
//! `HoldNoteBody`, including the nested-object/default structure.
//!
//! The C# Mania hold is a top-level object that creates a head note, tail note,
//! and invisible body during `ApplyDefaults`. The Rust model keeps the same
//! nested objects so hold judgement can be ported without changing the shape.

use crate::beatmap::BeatmapDifficulty;
use crate::control_points::ControlPointInfo;
use crate::hit_result::HitResult;
use crate::hit_samples::HitSampleInfo;
use crate::hit_windows::HitWindows;
use crate::ruleset_hit_windows::ManiaHitWindows;

const CONTROL_POINT_LENIENCY: f64 = 1.0;
const TAIL_RELEASE_WINDOW_LENIENCE: f64 = 1.5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManiaNoteKind {
    Normal,
    Head,
    Tail,
}

/// Port of `ManiaHitObject`/`Note` (and the `HeadNote`/`TailNote` subclasses).
#[derive(Clone, Debug, PartialEq)]
pub struct ManiaNote {
    pub start_time: f64,
    pub column: i32,
    pub samples: Vec<HitSampleInfo>,
    pub kiai: bool,
    pub kind: ManiaNoteKind,
    pub hit_windows: ManiaHitWindows,
}

impl ManiaNote {
    pub fn new(
        start_time: f64,
        column: i32,
        samples: Vec<HitSampleInfo>,
        kind: ManiaNoteKind,
    ) -> Self {
        Self {
            start_time,
            column,
            samples,
            kiai: false,
            kind,
            hit_windows: ManiaHitWindows::new(),
        }
    }

    /// Port of the `HitObject.ApplyDefaultsToSelf` portion relevant to a note.
    pub fn apply_defaults(
        &mut self,
        control_point_info: &ControlPointInfo,
        difficulty: &BeatmapDifficulty,
    ) {
        self.kiai = control_point_info
            .effect_point_at(self.start_time + CONTROL_POINT_LENIENCY)
            .kiai_mode;
        self.hit_windows
            .set_difficulty(difficulty.overall_difficulty as f64);
    }

    /// Port of `HitObject.MaximumJudgementOffset` and `TailNote`'s override.
    pub fn maximum_judgement_offset(&self) -> f64 {
        let base = self.hit_windows.window_for(HitResult::Miss);

        if self.kind == ManiaNoteKind::Tail {
            base * TAIL_RELEASE_WINDOW_LENIENCE
        } else {
            base
        }
    }

    pub fn end_time(&self) -> f64 {
        self.start_time
    }
}

/// Port of `HoldNoteBody`.
#[derive(Clone, Debug, PartialEq)]
pub struct ManiaHoldNoteBody {
    pub start_time: f64,
    pub column: i32,
    pub duration: f64,
    pub kiai: bool,
}

impl ManiaHoldNoteBody {
    pub fn end_time(&self) -> f64 {
        self.start_time + self.duration
    }

    pub fn apply_defaults(&mut self, control_point_info: &ControlPointInfo) {
        self.kiai = control_point_info
            .effect_point_at(self.start_time + CONTROL_POINT_LENIENCY)
            .kiai_mode;
    }
}

/// Port of `HoldNote`.
#[derive(Clone, Debug, PartialEq)]
pub struct ManiaHoldNote {
    pub start_time: f64,
    pub duration: f64,
    pub column: i32,
    pub samples: Vec<HitSampleInfo>,
    pub kiai: bool,
    pub node_samples: Vec<Vec<HitSampleInfo>>,
    pub play_sliding_samples: bool,
    pub head: ManiaNote,
    pub tail: ManiaNote,
    pub body: ManiaHoldNoteBody,
}

impl ManiaHoldNote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start_time: f64,
        duration: f64,
        column: i32,
        samples: Vec<HitSampleInfo>,
        node_samples: Option<Vec<Vec<HitSampleInfo>>>,
        play_sliding_samples: bool,
    ) -> Self {
        let node_samples = node_samples
            .filter(|samples| !samples.is_empty())
            .unwrap_or_else(|| vec![samples.clone(), Vec::new()]);

        let head_samples = node_samples
            .first()
            .cloned()
            .unwrap_or_else(|| samples.clone());
        let tail_samples = node_samples
            .last()
            .cloned()
            .unwrap_or_else(|| samples.clone());

        Self {
            start_time,
            duration,
            column,
            samples,
            kiai: false,
            node_samples,
            play_sliding_samples,
            head: ManiaNote::new(start_time, column, head_samples, ManiaNoteKind::Head),
            tail: ManiaNote::new(
                start_time + duration,
                column,
                tail_samples,
                ManiaNoteKind::Tail,
            ),
            body: ManiaHoldNoteBody {
                start_time,
                column,
                duration,
                kiai: false,
            },
        }
    }

    pub fn end_time(&self) -> f64 {
        self.start_time + self.duration
    }

    pub fn get_node_samples(&self, node_index: usize) -> &[HitSampleInfo] {
        self.node_samples
            .get(node_index)
            .map(Vec::as_slice)
            .unwrap_or(self.samples.as_slice())
    }

    pub fn maximum_judgement_offset(&self) -> f64 {
        self.tail.maximum_judgement_offset()
    }

    /// Port of `HoldNote.ApplyDefaults` including nested-object application.
    pub fn apply_defaults(
        &mut self,
        control_point_info: &ControlPointInfo,
        difficulty: &BeatmapDifficulty,
    ) {
        self.kiai = control_point_info
            .effect_point_at(self.start_time + CONTROL_POINT_LENIENCY)
            .kiai_mode;

        self.head.apply_defaults(control_point_info, difficulty);
        self.tail.apply_defaults(control_point_info, difficulty);
        self.body.apply_defaults(control_point_info);
    }
}

/// A converted mania hit object.
#[derive(Clone, Debug, PartialEq)]
pub enum ManiaObject {
    Note(ManiaNote),
    Hold(ManiaHoldNote),
}

impl ManiaObject {
    pub fn start_time(&self) -> f64 {
        match self {
            Self::Note(note) => note.start_time,
            Self::Hold(hold) => hold.start_time,
        }
    }

    pub fn column(&self) -> i32 {
        match self {
            Self::Note(note) => note.column,
            Self::Hold(hold) => hold.column,
        }
    }

    pub fn end_time(&self) -> f64 {
        match self {
            Self::Note(note) => note.end_time(),
            Self::Hold(hold) => hold.end_time(),
        }
    }

    pub fn is_hold(&self) -> bool {
        matches!(self, Self::Hold(_))
    }

    pub fn apply_defaults(
        &mut self,
        control_point_info: &ControlPointInfo,
        difficulty: &BeatmapDifficulty,
    ) {
        match self {
            Self::Note(note) => note.apply_defaults(control_point_info, difficulty),
            Self::Hold(hold) => hold.apply_defaults(control_point_info, difficulty),
        }
    }
}
