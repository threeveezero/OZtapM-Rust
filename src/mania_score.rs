//! Mania scoring/accuracy/combo/rank state.
//!
//! Sources:
//! - `osu.Game/Rulesets/Scoring/ScoreProcessor.cs`
//! - `osu.Game.Rulesets.Mania/Scoring/ManiaScoreProcessor.cs`
//!
//! The port keeps the C# score formula, Mania's Perfect base values (305 for
//! accuracy, 300 for combo), the Mania combo multiplier, and the Mania rank
//! override (all-Great/Perfect gets X when there are no lower results).

use std::collections::BTreeMap;

use crate::hit_result::HitResult;
use crate::mania_beatmap::ManiaBeatmap;
use crate::mania_objects::ManiaObject;
use crate::mania_play::{ManiaPlayState, ManiaResultEvent};

const COMBO_BASE: f64 = 4.0;
const MAX_COMBO_FACTOR: f64 = 400.0;
const MAX_SCORE: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScoreRank {
    X,
    S,
    A,
    B,
    C,
    D,
    F,
}

#[derive(Clone, Debug)]
pub struct ManiaScoreState {
    pub total_score: i64,
    pub total_score_without_mods: i64,
    pub accuracy: f64,
    pub combo: i32,
    pub highest_combo: i32,
    pub rank: ScoreRank,
    pub maximum_total_score: i64,
    pub maximum_combo: i32,
    pub score_result_counts: BTreeMap<HitResult, i32>,
    pub maximum_result_counts: BTreeMap<HitResult, i32>,

    score_multiplier: f64,
    current_base_score: f64,
    current_maximum_base_score: f64,
    maximum_accuracy_judgement_count: i32,
    current_accuracy_judgement_count: i32,
    maximum_combo_portion: f64,
    current_combo_portion: f64,
    current_bonus_portion: f64,
}

impl ManiaScoreState {
    pub fn new(beatmap: &ManiaBeatmap) -> Self {
        let mut notes = 0usize;
        let mut holds = 0usize;

        for object in &beatmap.hit_objects {
            match object {
                ManiaObject::Note(_) => notes += 1,
                ManiaObject::Hold(_) => holds += 1,
            }
        }

        let accuracy_judgements = notes + holds * 2;
        let maximum_result_counts = BTreeMap::from([
            (HitResult::Perfect, accuracy_judgements as i32),
            (HitResult::IgnoreHit, (holds * 2) as i32),
        ]);

        let mut maximum_combo_portion = 0.0;
        for combo_after in 1..=accuracy_judgements {
            maximum_combo_portion +=
                mania_combo_score_change(HitResult::Perfect, combo_after as i32);
        }

        Self {
            total_score: 0,
            total_score_without_mods: 0,
            accuracy: 1.0,
            combo: 0,
            highest_combo: 0,
            rank: ScoreRank::X,
            maximum_total_score: MAX_SCORE as i64,
            maximum_combo: accuracy_judgements as i32,
            score_result_counts: BTreeMap::new(),
            maximum_result_counts,
            score_multiplier: 1.0,
            current_base_score: 0.0,
            current_maximum_base_score: 0.0,
            maximum_accuracy_judgement_count: accuracy_judgements as i32,
            current_accuracy_judgement_count: 0,
            maximum_combo_portion,
            current_combo_portion: 0.0,
            current_bonus_portion: 0.0,
        }
    }

    /// Recompute current score/accuracy/combo from the results currently
    /// applied in the gameplay state.
    pub fn from_play_state(play_state: &ManiaPlayState) -> Self {
        let mut state = Self::new(play_state.beatmap());

        for event in play_state.result_events() {
            state.apply_event(event);
        }

        state
    }

    /// Apply one judged result in gameplay order.
    pub fn apply_event(&mut self, event: ManiaResultEvent) {
        *self.score_result_counts.entry(event.result).or_insert(0) += 1;

        if event.result.increases_combo() {
            self.combo += 1;
        } else if event.result.breaks_combo() {
            self.combo = 0;
        }

        self.highest_combo = self.highest_combo.max(self.combo);

        if event.max_result.affects_accuracy() {
            self.current_maximum_base_score += base_score(event.max_result);
            self.current_accuracy_judgement_count += 1;
        }

        if event.result.affects_accuracy() {
            self.current_base_score += base_score(event.result);
        }

        if event.result.is_bonus() {
            self.current_bonus_portion += base_score(event.result);
        } else if event.result.is_scorable() {
            self.current_combo_portion += mania_combo_score_change(event.result, self.combo);
        }

        self.update_score();
    }

    fn update_score(&mut self) {
        self.accuracy = if self.current_maximum_base_score > 0.0 {
            self.current_base_score / self.current_maximum_base_score
        } else {
            1.0
        };

        let combo_progress = if self.maximum_combo_portion > 0.0 {
            self.current_combo_portion / self.maximum_combo_portion
        } else {
            1.0
        };
        let accuracy_progress = if self.maximum_accuracy_judgement_count > 0 {
            self.current_accuracy_judgement_count as f64
                / self.maximum_accuracy_judgement_count as f64
        } else {
            1.0
        };

        self.total_score_without_mods = compute_total_score(
            combo_progress,
            accuracy_progress,
            self.accuracy,
            self.current_bonus_portion,
        )
        .round_ties_even() as i64;
        self.total_score =
            (self.total_score_without_mods as f64 * self.score_multiplier).round_ties_even() as i64;
        self.rank = self.rank_from_score();
    }

    fn rank_from_score(&self) -> ScoreRank {
        let mut rank = base_rank_from_accuracy(self.accuracy);

        if rank == ScoreRank::S {
            let any_imperfect = self
                .score_result_counts
                .get(&HitResult::Good)
                .copied()
                .unwrap_or(0)
                > 0
                || self
                    .score_result_counts
                    .get(&HitResult::Ok)
                    .copied()
                    .unwrap_or(0)
                    > 0
                || self
                    .score_result_counts
                    .get(&HitResult::Meh)
                    .copied()
                    .unwrap_or(0)
                    > 0
                || self
                    .score_result_counts
                    .get(&HitResult::Miss)
                    .copied()
                    .unwrap_or(0)
                    > 0;

            if !any_imperfect {
                rank = ScoreRank::X;
            }
        }

        rank
    }

    /// Port of `ScoreProcessor.RankFromScore` without the no-fail rank.
    pub fn rank_from_accuracy(accuracy: f64) -> ScoreRank {
        base_rank_from_accuracy(accuracy)
    }
}

fn base_rank_from_accuracy(accuracy: f64) -> ScoreRank {
    if accuracy == 1.0 {
        ScoreRank::X
    } else if accuracy >= 0.95 {
        ScoreRank::S
    } else if accuracy >= 0.9 {
        ScoreRank::A
    } else if accuracy >= 0.8 {
        ScoreRank::B
    } else if accuracy >= 0.7 {
        ScoreRank::C
    } else {
        ScoreRank::D
    }
}

fn compute_total_score(
    combo_progress: f64,
    accuracy_progress: f64,
    accuracy: f64,
    bonus_portion: f64,
) -> f64 {
    150_000.0 * combo_progress
        + 850_000.0 * accuracy.powf(2.0 + 2.0 * accuracy) * accuracy_progress
        + bonus_portion
}

/// Port of `ManiaScoreProcessor.GetBaseScoreForResult`.
pub fn base_score(result: HitResult) -> f64 {
    match result {
        HitResult::Perfect => 305.0,
        HitResult::Great => 300.0,
        HitResult::Good => 200.0,
        HitResult::Ok => 100.0,
        HitResult::Meh => 50.0,
        HitResult::SmallTickHit | HitResult::SmallBonus => 10.0,
        HitResult::LargeTickHit => 30.0,
        HitResult::SliderTailHit => 150.0,
        HitResult::LargeBonus => 50.0,
        _ => 0.0,
    }
}

fn mania_combo_score_change(result: HitResult, combo_after: i32) -> f64 {
    let base = if result == HitResult::Perfect {
        300.0
    } else {
        base_score(result)
    };

    let combo_factor = (combo_after as f64)
        .ln()
        .max(0.5 * COMBO_BASE.ln())
        .min(MAX_COMBO_FACTOR.ln())
        / COMBO_BASE.ln();

    base * combo_factor
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_beatmap_decoder::LegacyBeatmapDecoder;
    use crate::mania_auto_generator::ManiaAutoGenerator;
    use crate::mania_beatmap_converter::ManiaBeatmapConverter;
    use crate::mania_play::ManiaPlayState;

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
    fn perfect_autoplay_reaches_one_million_and_full_combo() {
        let beatmap = map_with_objects(
            "0,192,1000,1,0,0:0:0:0:\n0,192,1500,1,0,0:0:0:0:\n0,192,2000,128,0,3000:0:0:0:0:\n",
        );
        let replay = ManiaAutoGenerator::new(&beatmap).generate();
        let mut play_state = ManiaPlayState::new(beatmap);
        play_state.apply_auto_replay(&replay);

        let score = ManiaScoreState::from_play_state(&play_state);

        assert_eq!(score.maximum_combo, 4);
        assert_eq!(score.combo, 4);
        assert_eq!(score.highest_combo, 4);
        assert_eq!(score.maximum_total_score, 1_000_000);
        assert_eq!(score.total_score, 1_000_000);
        assert_eq!(score.accuracy, 1.0);
        assert_eq!(score.rank, ScoreRank::X);
        assert_eq!(score.score_result_counts.get(&HitResult::Perfect), Some(&4));
        assert_eq!(
            score.score_result_counts.get(&HitResult::IgnoreHit),
            Some(&2)
        );
        assert_eq!(
            score.maximum_result_counts.get(&HitResult::Perfect),
            Some(&4)
        );
        assert_eq!(
            score.maximum_result_counts.get(&HitResult::IgnoreHit),
            Some(&2)
        );
    }

    #[test]
    fn one_miss_out_of_two_notes_matches_the_mania_formula() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n0,192,2000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);

        assert!(play_state.press(0, 1000.0));
        play_state.update(2137.0);

        let score = ManiaScoreState::from_play_state(&play_state);

        assert_eq!(score.combo, 0);
        assert_eq!(score.highest_combo, 1);
        assert_eq!(score.accuracy, 0.5);
        assert_eq!(score.rank, ScoreRank::D);
        assert_eq!(score.total_score, 181_250);
        assert_eq!(score.score_result_counts.get(&HitResult::Perfect), Some(&1));
        assert_eq!(score.score_result_counts.get(&HitResult::Miss), Some(&1));
    }

    #[test]
    fn all_great_rank_matches_the_mania_override() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let mut play_state = ManiaPlayState::new(beatmap);
        assert!(play_state.press(0, 1030.0));
        let score = ManiaScoreState::from_play_state(&play_state);

        assert_eq!(score.score_result_counts.get(&HitResult::Great), Some(&1));
        assert_eq!(score.rank, ScoreRank::X);
        assert!((score.accuracy - 300.0 / 305.0).abs() < 1e-12);
        assert_eq!(score.combo, 1);
        assert_eq!(score.highest_combo, 1);
        // Reference value from the built C# ManiaScoreProcessor.
        assert_eq!(score.total_score, 946_049);
    }

    #[test]
    fn zero_result_rank_is_x_with_full_accuracy() {
        let beatmap = map_with_objects("0,192,1000,1,0,0:0:0:0:\n");
        let play_state = ManiaPlayState::new(beatmap);
        let score = ManiaScoreState::from_play_state(&play_state);

        assert_eq!(score.accuracy, 1.0);
        assert_eq!(score.rank, ScoreRank::X);
        assert_eq!(score.total_score, 0);
    }
}
