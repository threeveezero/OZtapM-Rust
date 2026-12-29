//! Port of the mania health/fail rules.
//!
//! Sources:
//! - `osu.Game/Rulesets/Scoring/HealthProcessor.cs`
//! - `osu.Game/Rulesets/Scoring/DrainingHealthProcessor.cs`
//! - `osu.Game/Rulesets/Scoring/LegacyDrainingHealthProcessor.cs`
//! - `osu.Game.Rulesets.Mania/Scoring/ManiaHealthProcessor.cs`
//!
//! Mania has no continuous drain (`ComputeDrainRate` returns zero), but its
//! `HpMultiplierNormal` is still computed by the legacy simulation. Health then
//! changes only as results are applied.

use crate::difficulty::difficulty_range;
use crate::hit_result::HitResult;
use crate::mania_beatmap::ManiaBeatmap;
use crate::mania_objects::ManiaObject;
use crate::mania_play::{ManiaPlayState, ManiaResultEvent, ManiaResultPart};
use crate::mods::GameplayMods;

#[derive(Clone, Debug)]
pub struct ManiaHealthState {
    pub health: f64,
    pub has_failed: bool,
    pub hp_multiplier_normal: f64,

    drain_rate: f64,
    mods: GameplayMods,
}

impl ManiaHealthState {
    pub fn new(beatmap: &ManiaBeatmap) -> Self {
        Self::new_with_mods(beatmap, GameplayMods::default())
    }

    pub fn new_with_mods(beatmap: &ManiaBeatmap, mods: GameplayMods) -> Self {
        let drain_rate = beatmap.difficulty.drain_rate as f64;

        Self {
            health: 1.0,
            has_failed: false,
            hp_multiplier_normal: compute_hp_multiplier_normal(beatmap),
            drain_rate,
            mods,
        }
    }

    /// Recompute health/failure from the results currently applied to the
    /// gameplay state.
    pub fn from_play_state(play_state: &ManiaPlayState) -> Self {
        Self::from_play_state_with_mods(play_state, GameplayMods::default())
    }

    pub fn from_play_state_with_mods(play_state: &ManiaPlayState, mods: GameplayMods) -> Self {
        let mut state = Self::new_with_mods(play_state.beatmap(), mods);

        for event in play_state.result_events() {
            state.apply_event(event);
        }

        state
    }

    pub fn apply_event(&mut self, event: ManiaResultEvent) {
        if self.has_failed {
            return;
        }

        self.health =
            (self.health + self.health_increase(event.part, event.result)).clamp(0.0, 1.0);

        // DrainingHealthProcessor ignores fail checks for bonus results and
        // IgnoreHit. The legacy processors use a 1e-7 "almost zero" tolerance.
        let mut fail = !event.max_result.is_bonus()
            && event.result != HitResult::IgnoreHit
            && self.health < 1e-7;

        // ModSuddenDeath: fail on any non-hit result which affects combo.
        if self.mods.sudden_death && event.result.affects_combo() && !event.result.is_hit() {
            fail = true;
        }

        // ModPerfect: fail on any relevant result that is not the judgement's
        // max result. The min result is included because hold bodies have a
        // relevant ComboBreak minimum even though their max is IgnoreHit.
        if self.mods.perfect {
            let relevant = |result: HitResult| result.affects_accuracy() || result.affects_combo();

            if (relevant(event.min_result) || relevant(event.max_result) || relevant(event.result))
                && event.result != event.max_result
            {
                fail = true;
            }
        }

        if fail && !self.mods.no_fail {
            self.has_failed = true;
        }
    }

    fn health_increase(&self, part: ManiaResultPart, result: HitResult) -> f64 {
        match result {
            HitResult::Miss => {
                if matches!(part, ManiaResultPart::HoldHead | ManiaResultPart::HoldTail) {
                    -(self.drain_rate + 1.0) * 0.00375
                } else {
                    -(self.drain_rate + 1.0) * 0.0075
                }
            }
            HitResult::Meh => -(self.drain_rate + 1.0) * 0.0016,
            HitResult::Ok => 0.0,
            HitResult::Good => (0.004 - self.drain_rate * 0.0004) * self.hp_multiplier_normal,
            HitResult::Great => (0.005 - self.drain_rate * 0.0005) * self.hp_multiplier_normal,
            HitResult::Perfect => (0.0055 - self.drain_rate * 0.0005) * self.hp_multiplier_normal,
            _ => 0.0,
        }
    }
}

fn perfect_health_increase(drain_rate: f64, hp_multiplier_normal: f64) -> f64 {
    (0.0055 - drain_rate * 0.0005) * hp_multiplier_normal
}

/// Port of `LegacyDrainingHealthProcessor.ComputeDrainRate`, which mania uses
/// only to compute `HpMultiplierNormal`. Mania's `ComputeDrainRate` then returns
/// zero so no continuous health drain is applied.
fn compute_hp_multiplier_normal(beatmap: &ManiaBeatmap) -> f64 {
    let drain_rate = beatmap.difficulty.drain_rate as f64;
    let lowest_hp_ever = difficulty_range(drain_rate, 0.975, 0.8, 0.3);
    let lowest_hp_end = difficulty_range(drain_rate, 0.99, 0.9, 0.4);
    let hp_recovery_available = difficulty_range(drain_rate, 0.04, 0.02, 0.0);
    let drain_start_time = beatmap
        .hit_objects
        .first()
        .map(ManiaObject::start_time)
        .unwrap_or(0.0);

    if beatmap.hit_objects.is_empty() {
        return 1.0;
    }

    let mut hp_multiplier_normal = 1.0;
    let mut test_drop = 0.00025;
    let mut iterations = 0u64;

    loop {
        iterations += 1;
        if iterations > 100_000 {
            return hp_multiplier_normal;
        }

        let mut current_hp = 1.0;
        let mut current_hp_uncapped = 1.0;
        let mut last_time = drain_start_time;
        let mut current_break = 0usize;
        let mut fail = false;
        let mut top_level_object_count = 0usize;

        for object in &beatmap.hit_objects {
            top_level_object_count += 1;

            while current_break < beatmap.breaks.len()
                && beatmap.breaks[current_break].end <= object.start_time()
            {
                last_time = object.start_time();
                current_break += 1;
            }

            reduce_hp(
                test_drop * (object.start_time() - last_time),
                &mut current_hp,
                &mut current_hp_uncapped,
            );
            last_time = object.end_time();

            if current_hp <= lowest_hp_ever {
                fail = true;
                test_drop *= 0.96;
                break;
            }

            let hp_reduction = test_drop * (object.end_time() - object.start_time());
            let hp_overkill = (hp_reduction - current_hp).max(0.0);
            reduce_hp(hp_reduction, &mut current_hp, &mut current_hp_uncapped);

            // Mania's nested max-result increases are two Perfects on a hold
            // (head and tail) and none on a note.
            let nested_perfects = match object {
                ManiaObject::Note(_) => 0,
                ManiaObject::Hold(_) => 2,
            };

            for _ in 0..nested_perfects {
                increase_hp(
                    perfect_health_increase(drain_rate, hp_multiplier_normal),
                    &mut current_hp,
                    &mut current_hp_uncapped,
                );
            }

            if hp_overkill > 0.0 && current_hp - hp_overkill <= lowest_hp_ever {
                fail = true;
                test_drop *= 0.96;
                break;
            }

            // The top-level note's own max result is Perfect; a top-level hold
            // has IgnoreHit, which does not change health.
            if matches!(object, ManiaObject::Note(_)) {
                increase_hp(
                    perfect_health_increase(drain_rate, hp_multiplier_normal),
                    &mut current_hp,
                    &mut current_hp_uncapped,
                );
            }
        }

        if top_level_object_count == 0 {
            return hp_multiplier_normal;
        }

        if !fail && current_hp < lowest_hp_end {
            fail = true;
            test_drop *= 0.94;
            hp_multiplier_normal *= 1.01;
        }

        let recovery = (current_hp_uncapped - 1.0) / top_level_object_count.max(1) as f64;

        if !fail && recovery < hp_recovery_available {
            fail = true;
            test_drop *= 0.96;
            hp_multiplier_normal *= 1.01;
        }

        if !fail && hp_multiplier_normal.is_infinite() {
            return 1.0;
        }

        if !fail {
            return hp_multiplier_normal;
        }
    }
}

fn reduce_hp(amount: f64, current_hp: &mut f64, current_hp_uncapped: &mut f64) {
    *current_hp_uncapped = (*current_hp_uncapped - amount).max(0.0);
    *current_hp = (*current_hp - amount).max(0.0);
}

fn increase_hp(amount: f64, current_hp: &mut f64, current_hp_uncapped: &mut f64) {
    *current_hp_uncapped += amount;
    *current_hp = (*current_hp + amount).max(0.0).min(1.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_beatmap_decoder::LegacyBeatmapDecoder;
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
HPDrainRate: 5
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
    fn perfect_play_stays_at_full_health() {
        let beatmap = map_with_objects(
            "0,192,1000,1,0,0:0:0:0:\n0,192,1500,1,0,0:0:0:0:\n0,192,2000,128,0,3000:0:0:0:0:\n",
        );
        let mut play_state = ManiaPlayState::new(beatmap);
        let replay =
            crate::mania_auto_generator::ManiaAutoGenerator::new(play_state.beatmap()).generate();
        play_state.apply_auto_replay(&replay);

        let health = ManiaHealthState::from_play_state(&play_state);

        assert_eq!(health.health, 1.0);
        assert!(!health.has_failed);
    }

    #[test]
    fn one_note_miss_lowers_health_by_the_legacy_formula() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n0,192,2000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);

        play_state.update(1200.0);

        let health = ManiaHealthState::from_play_state(&play_state);

        // HPDrainRate 5: -(5 + 1) * 0.0075.
        assert!((health.health - (1.0 - 0.045)).abs() < 1e-12);
        assert!((health.health - 0.955).abs() < 1e-12);
        assert!(!health.has_failed);
    }

    #[test]
    fn perfect_after_miss_uses_the_hp_multiplier() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n0,192,2000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);

        play_state.update(1200.0);
        assert!(play_state.press(0, 2000.0));

        let health = ManiaHealthState::from_play_state(&play_state);
        let expected_health = 1.0 - 0.045 + (0.0055 - 5.0 * 0.0005) * health.hp_multiplier_normal;

        assert!((health.health - expected_health).abs() < 1e-12);
        // Reference value from the built C# ManiaHealthProcessor.
        assert!((health.health - 0.9750679794303347).abs() < 1e-12);
    }

    #[test]
    fn hold_head_and_tail_misses_use_the_smaller_penalty() {
        let beatmap = map_with_objects("0,192,1000,128,0,1500:0:0:0:0:\n");
        let mut health = ManiaHealthState::new(&beatmap);

        let event = |part, result, sequence| ManiaResultEvent {
            part,
            result,
            min_result: HitResult::Miss,
            max_result: HitResult::Perfect,
            raw_time: 1000.0,
            sequence,
        };

        health.apply_event(event(ManiaResultPart::HoldHead, HitResult::Miss, 1));
        assert!((health.health - 0.9775).abs() < 1e-12);

        health.apply_event(event(ManiaResultPart::HoldTail, HitResult::Miss, 2));
        assert!((health.health - 0.955).abs() < 1e-12);

        // Body and top-level hold results are Ignore/ComboBreak and do not
        // change health.
        health.apply_event(ManiaResultEvent {
            part: ManiaResultPart::HoldBody,
            result: HitResult::ComboBreak,
            min_result: HitResult::ComboBreak,
            max_result: HitResult::IgnoreHit,
            raw_time: 1500.0,
            sequence: 3,
        });
        health.apply_event(ManiaResultEvent {
            part: ManiaResultPart::HoldTop,
            result: HitResult::IgnoreMiss,
            min_result: HitResult::IgnoreMiss,
            max_result: HitResult::IgnoreHit,
            raw_time: 1500.0,
            sequence: 4,
        });

        assert!((health.health - 0.955).abs() < 1e-12);
        assert!(!health.has_failed);
    }

    #[test]
    fn hold_misses_then_note_perfect_matches_the_csharp_reference() {
        let beatmap = map_with_objects("0,192,1000,128,0,1500:0:0:0:0:\n0,192,2000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);

        play_state.update(1700.0);
        assert!(play_state.press(0, 2000.0));

        let health = ManiaHealthState::from_play_state(&play_state);

        // Reference value from the built C# ManiaHealthProcessor.
        assert!((health.health - 0.9684787213749712).abs() < 1e-12);
        assert!(!health.has_failed);
    }

    fn note_event(result: HitResult, sequence: u64) -> ManiaResultEvent {
        ManiaResultEvent {
            part: ManiaResultPart::Note,
            result,
            min_result: HitResult::Miss,
            max_result: HitResult::Perfect,
            raw_time: 1000.0,
            sequence,
        }
    }

    #[test]
    fn sudden_death_fails_on_the_first_miss() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut health = ManiaHealthState::new_with_mods(
            &beatmap,
            GameplayMods {
                sudden_death: true,
                ..GameplayMods::default()
            },
        );

        health.apply_event(note_event(HitResult::Miss, 1));

        assert!(health.has_failed);
        assert!((health.health - 0.955).abs() < 1e-12);
    }

    #[test]
    fn perfect_fails_on_a_non_perfect_note_but_not_a_perfect_one() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mods = GameplayMods {
            perfect: true,
            ..GameplayMods::default()
        };

        let mut failed = ManiaHealthState::new_with_mods(&beatmap, mods);
        failed.apply_event(note_event(HitResult::Great, 1));
        assert!(failed.has_failed);
        assert_eq!(failed.health, 1.0);

        let mut still_playing = ManiaHealthState::new_with_mods(&beatmap, mods);
        still_playing.apply_event(note_event(HitResult::Perfect, 1));
        assert!(!still_playing.has_failed);
    }

    #[test]
    fn perfect_fails_on_a_broken_hold_body() {
        let beatmap = map_with_objects("0,192,1000,128,0,1500:0:0:0:0:\n");
        let mut health = ManiaHealthState::new_with_mods(
            &beatmap,
            GameplayMods {
                perfect: true,
                ..GameplayMods::default()
            },
        );

        health.apply_event(ManiaResultEvent {
            part: ManiaResultPart::HoldBody,
            result: HitResult::ComboBreak,
            min_result: HitResult::ComboBreak,
            max_result: HitResult::IgnoreHit,
            raw_time: 1500.0,
            sequence: 2,
        });

        assert!(health.has_failed);
    }

    #[test]
    fn no_fail_allows_zero_health_without_failing() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut health = ManiaHealthState::new_with_mods(
            &beatmap,
            GameplayMods {
                no_fail: true,
                ..GameplayMods::default()
            },
        );

        for sequence in 1..=30 {
            health.apply_event(note_event(HitResult::Miss, sequence));
        }

        assert_eq!(health.health, 0.0);
        assert!(!health.has_failed);
    }

    #[test]
    fn incremental_result_events_are_consumed_once() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);
        assert!(play_state.press(0, 1000.0));

        let mut health = ManiaHealthState::new(play_state.beatmap());
        let events = play_state.result_events_since(0);
        assert_eq!(events.len(), 1);
        let sequence = events[0].sequence;

        for event in events {
            health.apply_event(event);
        }

        assert_eq!(health.health, 1.0);
        assert!(play_state.result_events_since(sequence).is_empty());
    }

    #[test]
    fn zero_health_fails() {
        let mut objects = String::new();
        for index in 0..30 {
            objects.push_str(&format!("0,192,{},1,0,0:0:0:0:\n", 1000 + index * 200));
        }
        let beatmap = map_with_objects(&objects);
        let mut play_state = ManiaPlayState::new(beatmap);
        play_state.update(8000.0);

        let health = ManiaHealthState::from_play_state(&play_state);

        assert!(health.has_failed);
        assert!(health.health < 1e-7);
    }
}
