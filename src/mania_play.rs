//! Headless mania gameplay state: input -> note/head/tail/body judgement.
//!
//! This is a port of the judgement rules in
//! `DrawableManiaHitObject`/`DrawableNote`/`DrawableHoldNote`,
//! `OrderedHitPolicy`, and the relevant `DrawableHitObject` result handling.
//! It deliberately does not include rendering, skinning, sample playback, or
//! score processing.
//!
//! The C# game uses drawable/scene-graph lifetimes and frame callbacks. This
//! module keeps the same rules in a deterministic state machine so both manual
//! input and autoplay replay frames can drive it and so it can be tested
//! without a window.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::hit_result::HitResult;
use crate::hit_windows::HitWindows;
use crate::mania_beatmap::ManiaBeatmap;
use crate::mania_objects::ManiaObject;
use crate::mania_replay::ManiaReplay;
use crate::ruleset_hit_windows::ManiaHitWindows;

const RELEASE_WINDOW_LENIENCE: f64 = 1.5;

/// A monotonic application sequence used to preserve judgement order when
/// collecting results for score/health processing.
static NEXT_RESULT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JudgementState {
    pub result: Option<HitResult>,
    pub raw_time: Option<f64>,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManiaResultPart {
    Note,
    HoldHead,
    HoldTail,
    HoldBody,
    HoldTop,
}

/// A judged result in application order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ManiaResultEvent {
    pub part: ManiaResultPart,
    pub result: HitResult,
    pub min_result: HitResult,
    pub max_result: HitResult,
    pub raw_time: f64,
    pub sequence: u64,
}

impl JudgementState {
    pub fn is_judged(&self) -> bool {
        self.result.is_some()
    }

    pub fn is_hit(&self) -> bool {
        self.result.is_some_and(HitResult::is_hit)
    }

    fn apply(&mut self, result: HitResult, time: f64) {
        if self.result.is_none() {
            self.result = Some(result);
            self.raw_time = Some(time);
            self.sequence = NEXT_RESULT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn miss_if_unjudged(&mut self, time: f64) {
        self.apply(HitResult::Miss, time);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoteRuntime {
    pub start_time: f64,
    pub column: i32,
    pub hit_windows: ManiaHitWindows,
    pub state: JudgementState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoldRuntime {
    pub start_time: f64,
    pub end_time: f64,
    pub column: i32,
    pub head_time: f64,
    pub tail_time: f64,
    pub head_hit_windows: ManiaHitWindows,
    pub tail_hit_windows: ManiaHitWindows,
    pub head: JudgementState,
    pub tail: JudgementState,
    pub body: JudgementState,
    pub top: JudgementState,
    pub holding: bool,
    pub hold_state_reports: Vec<(f64, bool)>,
}

impl HoldRuntime {
    fn report_hold_state(&mut self, time: f64, holding: bool) {
        if self.holding != holding {
            self.hold_state_reports.push((time, holding));
            self.holding = holding;
        }
    }

    fn is_fully_judged(&self) -> bool {
        self.head.is_judged()
            && self.tail.is_judged()
            && self.body.is_judged()
            && self.top.is_judged()
    }

    fn finalize_top_if_possible(&mut self, time: f64) {
        if self.top.is_judged() || !self.tail.is_judged() {
            return;
        }

        let tail_hit = self.tail.is_hit();

        if tail_hit {
            self.top.apply(HitResult::IgnoreHit, time);
        } else {
            self.top.apply(HitResult::IgnoreMiss, time);
            self.report_hold_state(time, false);
        }

        if !self.body.is_judged() {
            self.body.apply(
                if tail_hit {
                    HitResult::IgnoreHit
                } else {
                    HitResult::ComboBreak
                },
                time,
            );
        }

        self.report_hold_state(time, false);
    }

    fn force_miss(&mut self, time: f64) {
        // OrderedHitPolicy enumerates the top-level hold first, then its
        // nested head, tail, and body.
        if self.top.result.is_none() {
            self.top.apply(HitResult::IgnoreMiss, time);
        }
        self.head.miss_if_unjudged(time);
        self.tail.miss_if_unjudged(time);
        if self.body.result.is_none() {
            self.body.apply(HitResult::ComboBreak, time);
        }
        self.report_hold_state(time, false);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeObject {
    Note(NoteRuntime),
    Hold(HoldRuntime),
}

impl RuntimeObject {
    pub fn start_time(&self) -> f64 {
        match self {
            Self::Note(note) => note.start_time,
            Self::Hold(hold) => hold.start_time,
        }
    }

    pub fn end_time(&self) -> f64 {
        match self {
            Self::Note(note) => note.start_time,
            Self::Hold(hold) => hold.end_time,
        }
    }

    pub fn column(&self) -> i32 {
        match self {
            Self::Note(note) => note.column,
            Self::Hold(hold) => hold.column,
        }
    }

    pub fn is_fully_judged(&self) -> bool {
        match self {
            Self::Note(note) => note.state.is_judged(),
            Self::Hold(hold) => hold.is_fully_judged(),
        }
    }
}

pub struct ManiaPlayState {
    beatmap: ManiaBeatmap,
    objects: Vec<RuntimeObject>,
    column_objects: Vec<Vec<usize>>,
    next_in_column: Vec<Option<usize>>,
    release_lenience: f64,
}

impl ManiaPlayState {
    pub fn new(beatmap: ManiaBeatmap) -> Self {
        let mut objects = Vec::with_capacity(beatmap.hit_objects.len());

        for object in &beatmap.hit_objects {
            match object {
                ManiaObject::Note(note) => objects.push(RuntimeObject::Note(NoteRuntime {
                    start_time: note.start_time,
                    column: note.column,
                    hit_windows: note.hit_windows,
                    state: JudgementState::default(),
                })),
                ManiaObject::Hold(hold) => objects.push(RuntimeObject::Hold(HoldRuntime {
                    start_time: hold.start_time,
                    end_time: hold.end_time(),
                    column: hold.column,
                    head_time: hold.head.start_time,
                    tail_time: hold.tail.start_time,
                    head_hit_windows: hold.head.hit_windows,
                    tail_hit_windows: hold.tail.hit_windows,
                    head: JudgementState::default(),
                    tail: JudgementState::default(),
                    body: JudgementState::default(),
                    top: JudgementState::default(),
                    holding: false,
                    hold_state_reports: vec![(f64::NEG_INFINITY, false)],
                })),
            }
        }

        let total_columns = beatmap.total_columns().max(1) as usize;
        let mut column_objects = vec![Vec::new(); total_columns];

        for (index, object) in objects.iter().enumerate() {
            let column = object.column().max(0) as usize;

            if let Some(column_list) = column_objects.get_mut(column) {
                column_list.push(index);
            }
        }

        let mut next_in_column = vec![None; objects.len()];

        for column_list in &column_objects {
            for pair in column_list.windows(2) {
                next_in_column[pair[0]] = Some(pair[1]);
            }
        }

        Self {
            beatmap,
            objects,
            column_objects,
            next_in_column,
            release_lenience: RELEASE_WINDOW_LENIENCE,
        }
    }

    /// Tighten judging before play starts. `multiplier` shrinks every hit
    /// window (1.4 is lazer's Hard Rock); `release_lenience` widens long note
    /// releases (lazer uses 1.5, 1.0 is as strict as a press).
    pub fn set_strictness(&mut self, multiplier: f64, release_lenience: f64) {
        self.release_lenience = release_lenience;
        for object in &mut self.objects {
            match object {
                RuntimeObject::Note(note) => {
                    note.hit_windows.set_difficulty_multiplier(multiplier)
                }
                RuntimeObject::Hold(hold) => {
                    hold.head_hit_windows.set_difficulty_multiplier(multiplier);
                    hold.tail_hit_windows.set_difficulty_multiplier(multiplier);
                }
            }
        }
    }

    pub fn beatmap(&self) -> &ManiaBeatmap {
        &self.beatmap
    }

    pub fn objects(&self) -> &[RuntimeObject] {
        &self.objects
    }

    /// Whether every top-level note/hold has received all of its judgements.
    pub fn all_objects_judged(&self) -> bool {
        self.objects.iter().all(RuntimeObject::is_fully_judged)
    }

    /// Whether any hold note is currently being held. The stable mania skin
    /// preview tints the combo counter with `ColourHold` while this is true.
    pub fn any_hold_active(&self) -> bool {
        self.objects
            .iter()
            .any(|object| matches!(object, RuntimeObject::Hold(hold) if hold.holding))
    }

    /// Collect currently applied judgements in application order.
    pub fn result_events(&self) -> Vec<ManiaResultEvent> {
        self.result_events_since(0)
    }

    /// Collect applications newer than `sequence` in application order.
    /// Used by incremental health processing without re-scoring the whole map.
    pub fn result_events_since(&self, sequence: u64) -> Vec<ManiaResultEvent> {
        let mut events = Vec::new();

        for object in &self.objects {
            match object {
                RuntimeObject::Note(note) => {
                    if let (Some(result), Some(raw_time)) = (note.state.result, note.state.raw_time)
                    {
                        if note.state.sequence > sequence {
                            events.push(ManiaResultEvent {
                                part: ManiaResultPart::Note,
                                result,
                                min_result: HitResult::Miss,
                                max_result: HitResult::Perfect,
                                raw_time,
                                sequence: note.state.sequence,
                            });
                        }
                    }
                }
                RuntimeObject::Hold(hold) => {
                    let parts = [
                        (
                            &hold.head,
                            HitResult::Miss,
                            HitResult::Perfect,
                            ManiaResultPart::HoldHead,
                        ),
                        (
                            &hold.tail,
                            HitResult::Miss,
                            HitResult::Perfect,
                            ManiaResultPart::HoldTail,
                        ),
                        (
                            &hold.body,
                            HitResult::ComboBreak,
                            HitResult::IgnoreHit,
                            ManiaResultPart::HoldBody,
                        ),
                        (
                            &hold.top,
                            HitResult::IgnoreMiss,
                            HitResult::IgnoreHit,
                            ManiaResultPart::HoldTop,
                        ),
                    ];

                    for (state, min_result, max_result, part) in parts {
                        if let (Some(result), Some(raw_time)) = (state.result, state.raw_time) {
                            if state.sequence > sequence {
                                events.push(ManiaResultEvent {
                                    part,
                                    result,
                                    min_result,
                                    max_result,
                                    raw_time,
                                    sequence: state.sequence,
                                });
                            }
                        }
                    }
                }
            }
        }

        events.sort_by_key(|event| event.sequence);
        events
    }

    /// Whether a top-level object can be hit under the per-column note lock.
    fn is_hittable(&self, index: usize, time: f64) -> bool {
        self.next_in_column[index]
            .map(|next| time < self.objects[next].start_time())
            .unwrap_or(true)
    }

    /// Port of `Column.OnNewResult` -> `OrderedHitPolicy.HandleHit`.
    fn force_miss_earlier_in_column(&mut self, column: i32, target_time: f64, time: f64) {
        let column = column.max(0) as usize;
        let Some(indices) = self.column_objects.get(column).cloned() else {
            return;
        };

        for index in indices {
            let end_time = self.objects[index].end_time();

            // The C# policy stops at the first alive object whose end time is
            // not before the hit object's start time.
            if end_time >= target_time {
                break;
            }

            match &mut self.objects[index] {
                RuntimeObject::Note(note) => note.state.miss_if_unjudged(time),
                RuntimeObject::Hold(hold) => hold.force_miss(time),
            }
        }
    }

    /// Feed one key press. Returns whether the press changed a judgement.
    pub fn press(&mut self, column: i32, time: f64) -> bool {
        let column = column.max(0) as usize;
        let Some(indices) = self.column_objects.get(column).cloned() else {
            return false;
        };

        for index in indices {
            if self.objects[index].is_fully_judged() || !self.is_hittable(index, time) {
                continue;
            }

            let (handled, force_miss_target) = match &mut self.objects[index] {
                RuntimeObject::Note(note) => {
                    let result = note.hit_windows.result_for(time - note.start_time);

                    if result != HitResult::None {
                        note.state.apply(result, time);
                        (
                            true,
                            if result.is_hit() {
                                Some(note.start_time)
                            } else {
                                None
                            },
                        )
                    } else {
                        (false, None)
                    }
                }
                RuntimeObject::Hold(hold) => {
                    // The hold cannot be started during its late tail-lenience
                    // window (see DrawableHoldNote.OnPressed).
                    if time > hold.tail_time
                        && !hold.tail_hit_windows.can_be_hit(time - hold.tail_time)
                    {
                        continue;
                    }

                    let time_offset = time - hold.head_time;
                    let hold_started =
                        time_offset >= -hold.head_hit_windows.window_for(HitResult::Miss);

                    if hold_started {
                        hold.report_hold_state(time, true);
                    }

                    let head_result = if hold.head.is_judged() {
                        None
                    } else {
                        let result = hold.head_hit_windows.result_for(time_offset);
                        (result != HitResult::None).then_some(result)
                    };

                    if let Some(result) = head_result {
                        hold.head.apply(result, time);
                    }

                    let force_miss_target = if head_result.is_some_and(HitResult::is_hit) {
                        Some(hold.head_time)
                    } else {
                        None
                    };

                    (head_result.is_some() || hold_started, force_miss_target)
                }
            };

            if let Some(target) = force_miss_target {
                self.force_miss_earlier_in_column(column as i32, target, time);
            }

            if handled {
                return true;
            }
        }

        false
    }

    /// Feed one key release.
    pub fn release(&mut self, column: i32, time: f64) -> bool {
        let column = column.max(0) as usize;
        let Some(indices) = self.column_objects.get(column).cloned() else {
            return false;
        };

        let mut handled = false;
        let mut tail_targets = Vec::new();
        let lenience = self.release_lenience;

        for index in indices {
            let RuntimeObject::Hold(hold) = &mut self.objects[index] else {
                continue;
            };

            if !hold.holding || hold.is_fully_judged() {
                continue;
            }

            handled = true;

            if !hold.tail.is_judged() {
                let offset = (time - hold.tail_time) / lenience;

                let mut result = hold.tail_hit_windows.result_for(offset);

                if result != HitResult::None {
                    let has_combo_break =
                        !hold.head.is_hit() || hold.body.result == Some(HitResult::ComboBreak);

                    if result > HitResult::Meh && has_combo_break {
                        result = HitResult::Meh;
                    }

                    hold.tail.apply(result, time);

                    if result.is_hit() {
                        tail_targets.push(hold.tail_time);
                    }
                }
            }

            if !hold.body.is_judged() {
                hold.body.apply(
                    if hold.tail.is_hit() {
                        HitResult::IgnoreHit
                    } else {
                        HitResult::ComboBreak
                    },
                    time,
                );
            }

            hold.report_hold_state(time, false);
            hold.finalize_top_if_possible(time);
        }

        // Tail hits participate in the ordered hit policy just like head and
        // ordinary note hits. The C# policy uses the tail's start time.
        for target in tail_targets {
            self.force_miss_earlier_in_column(column as i32, target, time);
        }

        handled
    }

    /// Advance time, applying automatic misses and finalizing holds.
    pub fn update(&mut self, time: f64) {
        let lenience = self.release_lenience;
        for object in &mut self.objects {
            match object {
                RuntimeObject::Note(note) => {
                    if !note.state.is_judged()
                        && !note.hit_windows.can_be_hit(time - note.start_time)
                    {
                        note.state.miss_if_unjudged(time);
                    }
                }
                RuntimeObject::Hold(hold) => {
                    if !hold.head.is_judged()
                        && !hold.head_hit_windows.can_be_hit(time - hold.head_time)
                    {
                        hold.head.miss_if_unjudged(time);
                    }

                    if !hold.tail.is_judged()
                        && !hold
                            .tail_hit_windows
                            .can_be_hit((time - hold.tail_time) / lenience)
                    {
                        hold.tail.miss_if_unjudged(time);
                    }

                    hold.finalize_top_if_possible(time);

                    // If a hold head was missed, the body is only settled when
                    // the tail is judged.
                    if hold.tail.is_judged() && !hold.body.is_judged() {
                        hold.body.apply(
                            if hold.tail.is_hit() {
                                HitResult::IgnoreHit
                            } else {
                                HitResult::ComboBreak
                            },
                            time,
                        );
                    }
                }
            }
        }
    }

    /// Feed the generated autoplay frames through the same input/judgement
    /// state used by manual play.
    pub fn apply_auto_replay(&mut self, replay: &ManiaReplay) {
        let mut pressed: Vec<i32> = Vec::new();

        for frame in &replay.frames {
            self.update(frame.time);

            for &column in &pressed {
                if !frame.actions.contains(&column) {
                    self.release(column, frame.time);
                }
            }

            for &column in &frame.actions {
                if !pressed.contains(&column) {
                    self.press(column, frame.time);
                }
            }

            pressed = frame.actions.clone();
            self.update(frame.time);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_beatmap_decoder::LegacyBeatmapDecoder;
    use crate::mania_auto_generator::ManiaAutoGenerator;
    use crate::mania_beatmap_converter::ManiaBeatmapConverter;

    fn convert(input: &str) -> ManiaBeatmap {
        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);
        assert!(decoder.errors().is_empty(), "{:?}", decoder.errors());
        ManiaBeatmapConverter::new(&beatmap)
            .convert(&beatmap)
            .expect("mania conversion")
    }

    fn map_with_objects(objects: &str) -> ManiaBeatmap {
        convert(&format!(
            r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 5

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
{objects}
"#
        ))
    }

    #[test]
    fn autoplay_produces_perfect_notes_and_complete_holds() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n0,192,2000,128,0,3000:0:0:0:0:\n");
        let replay = ManiaAutoGenerator::new(&beatmap).generate();
        let mut state = ManiaPlayState::new(beatmap);
        state.apply_auto_replay(&replay);

        let RuntimeObject::Note(note) = &state.objects[0] else {
            panic!("expected note");
        };
        assert_eq!(note.state.result, Some(HitResult::Perfect));

        let RuntimeObject::Hold(hold) = &state.objects[1] else {
            panic!("expected hold");
        };
        assert_eq!(hold.head.result, Some(HitResult::Perfect));
        assert_eq!(hold.tail.result, Some(HitResult::Perfect));
        assert_eq!(hold.body.result, Some(HitResult::IgnoreHit));
        assert_eq!(hold.top.result, Some(HitResult::IgnoreHit));
        assert!(hold.is_fully_judged());
        assert!(!hold.holding);
    }

    #[test]
    fn pressing_thirty_ms_late_gets_great_not_perfect() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut state = ManiaPlayState::new(beatmap);

        assert!(state.press(0, 1030.0));

        let RuntimeObject::Note(note) = &state.objects[0] else {
            panic!("expected note");
        };
        assert_eq!(note.state.result, Some(HitResult::Great));
    }

    #[test]
    fn unplayed_note_misses_after_the_meh_window() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut state = ManiaPlayState::new(beatmap);

        state.update(1136.5);
        let RuntimeObject::Note(note) = &state.objects[0] else {
            panic!("expected note");
        };
        assert_eq!(note.state.result, None);

        state.update(1136.6);
        let RuntimeObject::Note(note) = &state.objects[0] else {
            panic!("expected note");
        };
        assert_eq!(note.state.result, Some(HitResult::Miss));
    }

    #[test]
    fn note_lock_skips_a_late_previous_note_and_force_misses_it() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n0,192,1050,1,0,0:0:0:0:\n");
        let mut state = ManiaPlayState::new(beatmap);

        // At 1050 the first note is still inside its window, but the second
        // note has started, so the first is no longer hittable.
        state.update(1050.0);
        assert!(state.press(0, 1050.0));

        let RuntimeObject::Note(first) = &state.objects[0] else {
            panic!("expected note");
        };
        let RuntimeObject::Note(second) = &state.objects[1] else {
            panic!("expected note");
        };

        assert_eq!(first.state.result, Some(HitResult::Miss));
        assert_eq!(second.state.result, Some(HitResult::Perfect));
    }

    #[test]
    fn early_hold_release_breaks_the_body_and_later_misses_the_tail() {
        let beatmap = map_with_objects("0,192,1000,128,0,2000:0:0:0:0:\n");
        let mut state = ManiaPlayState::new(beatmap);

        assert!(state.press(0, 1000.0));
        assert!(state.release(0, 1100.0));

        let RuntimeObject::Hold(hold) = &state.objects[0] else {
            panic!("expected hold");
        };
        assert_eq!(hold.head.result, Some(HitResult::Perfect));
        assert_eq!(hold.tail.result, None);
        assert_eq!(hold.body.result, Some(HitResult::ComboBreak));
        assert!(!hold.holding);

        state.update(2205.0);
        let RuntimeObject::Hold(hold) = &state.objects[0] else {
            panic!("expected hold");
        };
        assert_eq!(hold.tail.result, Some(HitResult::Miss));
        assert_eq!(hold.top.result, Some(HitResult::IgnoreMiss));
        assert_eq!(hold.body.result, Some(HitResult::ComboBreak));
    }

    #[test]
    fn strict_judging_narrows_the_windows() {
        let map = "osu file format v14\n\n[General]\nMode: 3\n\n[Difficulty]\nCircleSize:4\nOverallDifficulty:8\n\n[HitObjects]\n64,192,1000,1,0,0:0:0:0:\n";
        let mut normal = ManiaPlayState::new(convert(map));
        let mut strict = ManiaPlayState::new(convert(map));
        strict.set_strictness(1.4, 1.0);
        normal.press(0, 1035.0);
        strict.press(0, 1035.0);
        assert_eq!(normal.result_events()[0].result, HitResult::Great);
        assert_eq!(strict.result_events()[0].result, HitResult::Good);
    }
}
