//! Port of `osu.Game/Rulesets/Scoring/HitWindows.cs`.
//!
//! This is a trait in Rust where the C# implementation is an abstract base
//! class. The default behaviours are preserved exactly, including the fact that
//! `CanBeHit` does not take the absolute value of the offset.

use crate::hit_result::HitResult;

/// The successful results in increasing window size order.
const SUCCESSFUL_RESULTS: [HitResult; 5] = [
    HitResult::Meh,
    HitResult::Ok,
    HitResult::Good,
    HitResult::Great,
    HitResult::Perfect,
];

/// The primary results in numeric order (Miss first, Perfect last).
const PRIMARY_RESULTS: [HitResult; 6] = [
    HitResult::Miss,
    HitResult::Meh,
    HitResult::Ok,
    HitResult::Good,
    HitResult::Great,
    HitResult::Perfect,
];

/// A set of timing windows for hit-window-based gameplay.
pub trait HitWindows {
    /// Whether a result can be achieved with these windows.
    fn is_hit_result_allowed(&self, _result: HitResult) -> bool {
        true
    }

    /// Sets the timing windows for a difficulty (typically OD).
    fn set_difficulty(&mut self, difficulty: f64);

    /// One half of the hit window for a result, in milliseconds.
    ///
    /// The C# implementation throws for unsupported results; callers must check
    /// `is_hit_result_allowed` first.
    fn window_for(&self, result: HitResult) -> f64;

    /// The result with the largest successful window that is allowed.
    fn lowest_successful_hit_result(&self) -> HitResult {
        SUCCESSFUL_RESULTS
            .iter()
            .copied()
            .find(|&result| self.is_hit_result_allowed(result))
            .unwrap_or(HitResult::None)
    }

    /// All allowed primary results and their windows, from Miss to Perfect.
    fn all_available_windows(&self) -> Vec<(HitResult, f64)> {
        PRIMARY_RESULTS
            .iter()
            .copied()
            .filter(|&result| self.is_hit_result_allowed(result))
            .map(|result| (result, self.window_for(result)))
            .collect()
    }

    /// The judgement for a time offset.
    fn result_for(&self, time_offset: f64) -> HitResult {
        let offset = time_offset.abs();

        for result in [
            HitResult::Perfect,
            HitResult::Great,
            HitResult::Good,
            HitResult::Ok,
            HitResult::Meh,
            HitResult::Miss,
        ] {
            if self.is_hit_result_allowed(result) && offset <= self.window_for(result) {
                return result;
            }
        }

        HitResult::None
    }

    /// Whether an object can still be hit successfully at the given offset.
    fn can_be_hit(&self, time_offset: f64) -> bool {
        time_offset <= self.window_for(self.lowest_successful_hit_result())
    }
}

/// `HitWindows.Empty`: all results are allowed and every window is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmptyHitWindows;

impl HitWindows for EmptyHitWindows {
    fn is_hit_result_allowed(&self, _result: HitResult) -> bool {
        true
    }

    fn set_difficulty(&mut self, _difficulty: f64) {}

    fn window_for(&self, _result: HitResult) -> f64 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_windows_have_zero_width_and_allow_everything() {
        let windows = EmptyHitWindows;

        assert!(windows.is_hit_result_allowed(HitResult::Great));
        assert_eq!(windows.window_for(HitResult::Perfect), 0.0);
        assert_eq!(windows.result_for(0.0), HitResult::Perfect);
        assert_eq!(windows.result_for(0.1), HitResult::None);
        assert!(windows.can_be_hit(0.0));
        assert!(!windows.can_be_hit(0.1));
        assert_eq!(windows.lowest_successful_hit_result(), HitResult::Meh);
    }
}
