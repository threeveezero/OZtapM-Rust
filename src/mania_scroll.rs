//! Mania scroll-speed constants/formula from `DrawableManiaRuleset` and
//! `ManiaRulesetConfigManager`.
//!
//! TimeRange is the time (in milliseconds) represented by the full height of
//! the playfield. The game displays the configured scroll speed (default 29).

pub const DEFAULT_SCROLL_SPEED: f64 = 29.0;
pub const MIN_SCROLL_SPEED: f64 = 1.0;
pub const MAX_SCROLL_SPEED: f64 = 40.0;

/// Minimum time range (at scroll speed 40).
pub const MIN_TIME_RANGE: f64 = 290.0;
/// Maximum time range (at scroll speed 1).
pub const MAX_TIME_RANGE: f64 = 11485.0;

/// Port of `DrawableManiaRuleset.ComputeScrollTime`.
pub fn compute_scroll_time(scroll_speed: f64) -> f64 {
    MAX_TIME_RANGE / scroll_speed
}

/// Maps a song time difference to a vertical fraction of the playfield.
///
/// `0` is the judgement line, positive values are ahead (above it), and
/// negative values are past (below it). This is the same linear mapping used
/// by a downward-scrolling mania playfield.
pub fn time_offset_to_playfield_fraction(time_offset: f64, time_range: f64) -> f64 {
    time_offset / time_range
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scroll_speed_matches_the_mania_setting() {
        assert_eq!(DEFAULT_SCROLL_SPEED, 29.0);
        assert!((compute_scroll_time(DEFAULT_SCROLL_SPEED) - 396.0344827586207).abs() < 1e-9);
    }

    #[test]
    fn time_range_uses_the_csharp_formula() {
        // The C# comment says MIN_TIME_RANGE occurs at speed 40, but the actual
        // ComputeScrollTime implementation is MAX_TIME_RANGE / speed.
        assert_eq!(compute_scroll_time(MIN_SCROLL_SPEED), MAX_TIME_RANGE);
        assert!((compute_scroll_time(MAX_SCROLL_SPEED) - 11485.0 / 40.0).abs() < 1e-9);
    }
}
