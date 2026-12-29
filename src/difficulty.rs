//! Port of `osu.Game/Beatmaps/IBeatmapDifficultyInfo.cs`.
//!
//! The two-piece linear difficulty range is kept numerically identical to the
//! C# implementation, including the normalised `(difficulty - 5) / 5` curve.

/// A piecewise-linear difficulty curve (values at difficulty 0, 5, and 10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DifficultyRange {
    pub min: f64,
    pub mid: f64,
    pub max: f64,
}

impl DifficultyRange {
    pub const fn new(min: f64, mid: f64, max: f64) -> Self {
        Self { min, mid, max }
    }
}

/// Maps a difficulty value in `[0, 10]` to a two-piece linear range.
///
/// Mirrors `IBeatmapDifficultyInfo.DifficultyRange(double, double, double, double)`.
pub fn difficulty_range(difficulty: f64, min: f64, mid: f64, max: f64) -> f64 {
    let normalised = (difficulty - 5.0) / 5.0;

    if difficulty > 5.0 {
        mid + (max - mid) * normalised
    } else if difficulty < 5.0 {
        mid + (mid - min) * normalised
    } else {
        mid
    }
}

/// `IBeatmapDifficultyInfo.DifficultyRange(double, DifficultyRange)`.
pub fn difficulty_range_for(difficulty: f64, range: DifficultyRange) -> f64 {
    difficulty_range(difficulty, range.min, range.mid, range.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_three_anchor_points() {
        let range = DifficultyRange::new(20.0, 50.0, 80.0);

        assert_eq!(difficulty_range_for(0.0, range), 20.0);
        assert_eq!(difficulty_range_for(5.0, range), 50.0);
        assert_eq!(difficulty_range_for(10.0, range), 80.0);
    }

    #[test]
    fn interpolates_both_sides() {
        let range = DifficultyRange::new(20.0, 50.0, 80.0);

        assert_eq!(difficulty_range_for(2.5, range), 35.0);
        assert_eq!(difficulty_range_for(7.5, range), 65.0);
    }
}
