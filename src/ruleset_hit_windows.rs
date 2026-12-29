//! Ports of the concrete ruleset hit window classes in OZtapM.
//!
//! Sources:
//! - `osu.Game.Rulesets.Osu/Scoring/OsuHitWindows.cs`
//! - `osu.Game.Rulesets.Taiko/Scoring/TaikoHitWindows.cs`
//! - `osu.Game.Rulesets.Mania/Scoring/ManiaHitWindows.cs`
//! - `osu.Game/Rulesets/Scoring/DefaultHitWindows.cs`

use crate::difficulty::{difficulty_range_for, DifficultyRange};
use crate::hit_result::HitResult;
use crate::hit_windows::HitWindows;

/// osu!standard hit windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsuHitWindows {
    great: f64,
    ok: f64,
    meh: f64,
}

impl OsuHitWindows {
    pub const GREAT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(80.0, 50.0, 20.0);
    pub const OK_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(140.0, 100.0, 60.0);
    pub const MEH_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(200.0, 150.0, 100.0);
    pub const MISS_WINDOW: f64 = 400.0;

    pub fn new() -> Self {
        Self::default()
    }
}

impl HitWindows for OsuHitWindows {
    fn is_hit_result_allowed(&self, result: HitResult) -> bool {
        matches!(
            result,
            HitResult::Great | HitResult::Ok | HitResult::Meh | HitResult::Miss
        )
    }

    fn set_difficulty(&mut self, difficulty: f64) {
        // The C# implementation subtracts 0.5 after flooring.
        self.great = difficulty_range_for(difficulty, Self::GREAT_WINDOW_RANGE).floor() - 0.5;
        self.ok = difficulty_range_for(difficulty, Self::OK_WINDOW_RANGE).floor() - 0.5;
        self.meh = difficulty_range_for(difficulty, Self::MEH_WINDOW_RANGE).floor() - 0.5;
    }

    fn window_for(&self, result: HitResult) -> f64 {
        match result {
            HitResult::Great => self.great,
            HitResult::Ok => self.ok,
            HitResult::Meh => self.meh,
            HitResult::Miss => Self::MISS_WINDOW,
            _ => panic!("unsupported osu!standard hit result: {result:?}"),
        }
    }
}

/// osu!taiko hit windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct TaikoHitWindows {
    great: f64,
    ok: f64,
    miss: f64,
}

impl TaikoHitWindows {
    pub const GREAT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(50.0, 35.0, 20.0);
    pub const OK_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(120.0, 80.0, 50.0);
    pub const MISS_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(135.0, 95.0, 70.0);

    pub fn new() -> Self {
        Self::default()
    }
}

impl HitWindows for TaikoHitWindows {
    fn is_hit_result_allowed(&self, result: HitResult) -> bool {
        matches!(result, HitResult::Great | HitResult::Ok | HitResult::Miss)
    }

    fn set_difficulty(&mut self, difficulty: f64) {
        self.great = difficulty_range_for(difficulty, Self::GREAT_WINDOW_RANGE).floor() - 0.5;
        self.ok = difficulty_range_for(difficulty, Self::OK_WINDOW_RANGE).floor() - 0.5;
        self.miss = difficulty_range_for(difficulty, Self::MISS_WINDOW_RANGE).floor() - 0.5;
    }

    fn window_for(&self, result: HitResult) -> f64 {
        match result {
            HitResult::Great => self.great,
            HitResult::Ok => self.ok,
            HitResult::Miss => self.miss,
            _ => panic!("unsupported osu!taiko hit result: {result:?}"),
        }
    }
}

/// osu!mania hit windows, including the classic-mod and score-v2 branches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ManiaHitWindows {
    speed_multiplier: f64,
    difficulty_multiplier: f64,
    overall_difficulty: f64,
    classic_mod_active: bool,
    score_v2_active: bool,
    is_convert: bool,

    perfect: f64,
    great: f64,
    good: f64,
    ok: f64,
    meh: f64,
    miss: f64,
}

impl Default for ManiaHitWindows {
    fn default() -> Self {
        Self {
            speed_multiplier: 1.0,
            difficulty_multiplier: 1.0,
            overall_difficulty: 0.0,
            classic_mod_active: false,
            score_v2_active: false,
            is_convert: false,
            perfect: 0.0,
            great: 0.0,
            good: 0.0,
            ok: 0.0,
            meh: 0.0,
            miss: 0.0,
        }
    }
}

impl ManiaHitWindows {
    pub const PERFECT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(22.4, 19.4, 13.9);
    const GREAT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(64.0, 49.0, 34.0);
    const GOOD_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(97.0, 82.0, 67.0);
    const OK_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(127.0, 112.0, 97.0);
    const MEH_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(151.0, 136.0, 121.0);
    const MISS_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(188.0, 173.0, 158.0);

    pub fn new() -> Self {
        Self::default()
    }

    pub fn speed_multiplier(&self) -> f64 {
        self.speed_multiplier
    }

    pub fn set_speed_multiplier(&mut self, value: f64) {
        self.speed_multiplier = value;
        self.update_windows();
    }

    pub fn difficulty_multiplier(&self) -> f64 {
        self.difficulty_multiplier
    }

    pub fn set_difficulty_multiplier(&mut self, value: f64) {
        self.difficulty_multiplier = value;
        self.update_windows();
    }

    pub fn classic_mod_active(&self) -> bool {
        self.classic_mod_active
    }

    pub fn set_classic_mod_active(&mut self, value: bool) {
        self.classic_mod_active = value;
        self.update_windows();
    }

    pub fn score_v2_active(&self) -> bool {
        self.score_v2_active
    }

    pub fn set_score_v2_active(&mut self, value: bool) {
        self.score_v2_active = value;
        self.update_windows();
    }

    pub fn is_convert(&self) -> bool {
        self.is_convert
    }

    pub fn set_is_convert(&mut self, value: bool) {
        self.is_convert = value;
        self.update_windows();
    }

    fn total_multiplier(&self) -> f64 {
        self.speed_multiplier / self.difficulty_multiplier
    }

    fn update_windows(&mut self) {
        let total = self.total_multiplier();

        if self.classic_mod_active && !self.score_v2_active {
            if self.is_convert {
                self.perfect = (16.0 * total).floor() + 0.5;
                self.great = (if self.overall_difficulty.round_ties_even() > 4.0 {
                    34.0
                } else {
                    47.0
                } * total)
                    .floor()
                    + 0.5;
                self.good = (if self.overall_difficulty.round_ties_even() > 4.0 {
                    67.0
                } else {
                    77.0
                } * total)
                    .floor()
                    + 0.5;
                self.ok = (97.0 * total).floor() + 0.5;
                self.meh = (121.0 * total).floor() + 0.5;
                self.miss = (158.0 * total).floor() + 0.5;
            } else {
                let inverted_od: f64 = (10.0 - self.overall_difficulty).clamp(0.0, 10.0);

                self.perfect = (16.0 * total).floor() + 0.5;
                self.great = ((34.0 + 3.0 * inverted_od) * total).floor() + 0.5;
                self.good = ((67.0 + 3.0 * inverted_od) * total).floor() + 0.5;
                self.ok = ((97.0 + 3.0 * inverted_od) * total).floor() + 0.5;
                self.meh = ((121.0 + 3.0 * inverted_od) * total).floor() + 0.5;
                self.miss = ((158.0 + 3.0 * inverted_od) * total).floor() + 0.5;
            }
        } else {
            self.perfect =
                (difficulty_range_for(self.overall_difficulty, Self::PERFECT_WINDOW_RANGE) * total)
                    .floor()
                    + 0.5;
            self.great = (difficulty_range_for(self.overall_difficulty, Self::GREAT_WINDOW_RANGE)
                * total)
                .floor()
                + 0.5;
            self.good = (difficulty_range_for(self.overall_difficulty, Self::GOOD_WINDOW_RANGE)
                * total)
                .floor()
                + 0.5;
            self.ok = (difficulty_range_for(self.overall_difficulty, Self::OK_WINDOW_RANGE)
                * total)
                .floor()
                + 0.5;
            self.meh = (difficulty_range_for(self.overall_difficulty, Self::MEH_WINDOW_RANGE)
                * total)
                .floor()
                + 0.5;
            self.miss = (difficulty_range_for(self.overall_difficulty, Self::MISS_WINDOW_RANGE)
                * total)
                .floor()
                + 0.5;
        }
    }
}

impl HitWindows for ManiaHitWindows {
    fn is_hit_result_allowed(&self, result: HitResult) -> bool {
        matches!(
            result,
            HitResult::Perfect
                | HitResult::Great
                | HitResult::Good
                | HitResult::Ok
                | HitResult::Meh
                | HitResult::Miss
        )
    }

    fn set_difficulty(&mut self, difficulty: f64) {
        self.overall_difficulty = difficulty;
        self.update_windows();
    }

    fn window_for(&self, result: HitResult) -> f64 {
        match result {
            HitResult::Perfect => self.perfect,
            HitResult::Great => self.great,
            HitResult::Good => self.good,
            HitResult::Ok => self.ok,
            HitResult::Meh => self.meh,
            HitResult::Miss => self.miss,
            _ => panic!("unsupported osu!mania hit result: {result:?}"),
        }
    }
}

/// `DefaultHitWindows`, the reference implementation in the C# source.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultHitWindows {
    perfect: f64,
    great: f64,
    good: f64,
    ok: f64,
    meh: f64,
    miss: f64,
}

impl DefaultHitWindows {
    const PERFECT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(22.4, 19.4, 13.9);
    const GREAT_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(64.0, 49.0, 34.0);
    const GOOD_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(97.0, 82.0, 67.0);
    const OK_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(127.0, 112.0, 97.0);
    const MEH_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(151.0, 136.0, 121.0);
    const MISS_WINDOW_RANGE: DifficultyRange = DifficultyRange::new(188.0, 173.0, 158.0);

    pub fn new() -> Self {
        Self::default()
    }
}

impl HitWindows for DefaultHitWindows {
    fn set_difficulty(&mut self, difficulty: f64) {
        self.perfect = difficulty_range_for(difficulty, Self::PERFECT_WINDOW_RANGE);
        self.great = difficulty_range_for(difficulty, Self::GREAT_WINDOW_RANGE);
        self.good = difficulty_range_for(difficulty, Self::GOOD_WINDOW_RANGE);
        self.ok = difficulty_range_for(difficulty, Self::OK_WINDOW_RANGE);
        self.meh = difficulty_range_for(difficulty, Self::MEH_WINDOW_RANGE);
        self.miss = difficulty_range_for(difficulty, Self::MISS_WINDOW_RANGE);
    }

    fn window_for(&self, result: HitResult) -> f64 {
        match result {
            HitResult::Perfect => self.perfect,
            HitResult::Great => self.great,
            HitResult::Good => self.good,
            HitResult::Ok => self.ok,
            HitResult::Meh => self.meh,
            HitResult::Miss => self.miss,
            _ => panic!("unsupported default hit result: {result:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn osu_windows_match_at_od5() {
        let mut windows = OsuHitWindows::new();
        windows.set_difficulty(5.0);

        approx(windows.window_for(HitResult::Great), 49.5);
        approx(windows.window_for(HitResult::Ok), 99.5);
        approx(windows.window_for(HitResult::Meh), 149.5);
        approx(windows.window_for(HitResult::Miss), 400.0);

        assert_eq!(windows.result_for(49.5), HitResult::Great);
        assert_eq!(windows.result_for(49.6), HitResult::Ok);
        assert_eq!(windows.result_for(150.0), HitResult::Miss);
        assert_eq!(windows.result_for(400.1), HitResult::None);
        assert!(!windows.is_hit_result_allowed(HitResult::Perfect));
    }

    #[test]
    fn taiko_windows_match_at_od5() {
        let mut windows = TaikoHitWindows::new();
        windows.set_difficulty(5.0);

        approx(windows.window_for(HitResult::Great), 34.5);
        approx(windows.window_for(HitResult::Ok), 79.5);
        approx(windows.window_for(HitResult::Miss), 94.5);
        assert_eq!(windows.result_for(35.0), HitResult::Ok);
        assert_eq!(windows.result_for(80.0), HitResult::Miss);
    }

    #[test]
    fn mania_windows_match_at_od5_and_support_speed_multiplier() {
        let mut windows = ManiaHitWindows::new();
        windows.set_difficulty(5.0);

        approx(windows.window_for(HitResult::Perfect), 19.5);
        approx(windows.window_for(HitResult::Great), 49.5);
        approx(windows.window_for(HitResult::Good), 82.5);
        approx(windows.window_for(HitResult::Ok), 112.5);
        approx(windows.window_for(HitResult::Meh), 136.5);
        approx(windows.window_for(HitResult::Miss), 173.5);

        windows.set_speed_multiplier(1.2);
        approx(windows.window_for(HitResult::Perfect), 23.5);
        approx(windows.window_for(HitResult::Great), 58.5);
        approx(windows.window_for(HitResult::Miss), 207.5);
    }

    #[test]
    fn mania_classic_mod_uses_the_classic_window_formula() {
        let mut windows = ManiaHitWindows::new();
        windows.set_difficulty(5.0);
        windows.set_classic_mod_active(true);

        approx(windows.window_for(HitResult::Perfect), 16.5);
        approx(windows.window_for(HitResult::Great), 49.5);
        approx(windows.window_for(HitResult::Miss), 173.5);
    }

    #[test]
    fn default_windows_do_not_apply_the_floor_half_pixel_adjustment() {
        let mut windows = DefaultHitWindows::new();
        windows.set_difficulty(5.0);

        approx(windows.window_for(HitResult::Perfect), 19.4);
        approx(windows.window_for(HitResult::Great), 49.0);
        approx(windows.window_for(HitResult::Good), 82.0);
        approx(windows.window_for(HitResult::Miss), 173.0);
    }
}
