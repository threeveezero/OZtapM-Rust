//! Port of `osu.Game/Rulesets/Scoring/HitResult.cs`.
//!
//! The underlying discriminants are preserved because the C# scoring code
//! relies on numeric comparisons (for example, the `Miss..IgnoreMiss` range in
//! `IsScorable`). Display ordering uses the original `[Order]` values and is
//! kept separately.

use std::fmt;

/// A judgement result. Discriminants match the C# enum values.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(i32)]
pub enum HitResult {
    /// The object has not been judged yet.
    None = 0,
    /// The object was missed.
    Miss = 1,
    Meh = 2,
    Ok = 3,
    Good = 4,
    Great = 5,
    /// Optional timing window tighter than `Great`.
    Perfect = 6,
    SmallTickMiss = 7,
    SmallTickHit = 8,
    LargeTickMiss = 9,
    LargeTickHit = 10,
    SmallBonus = 11,
    LargeBonus = 12,
    IgnoreMiss = 13,
    IgnoreHit = 14,
    ComboBreak = 15,
    SliderTailHit = 16,
    LegacyComboIncrease = 99,
}

/// Display order from the C# `[Order]` attributes.
pub const DISPLAY_ORDER: [HitResult; 18] = [
    HitResult::Perfect,
    HitResult::Great,
    HitResult::Good,
    HitResult::Ok,
    HitResult::Meh,
    HitResult::Miss,
    HitResult::LargeTickHit,
    HitResult::SmallTickHit,
    HitResult::SliderTailHit,
    HitResult::LargeBonus,
    HitResult::SmallBonus,
    HitResult::LargeTickMiss,
    HitResult::SmallTickMiss,
    HitResult::IgnoreHit,
    HitResult::IgnoreMiss,
    HitResult::None,
    HitResult::ComboBreak,
    HitResult::LegacyComboIncrease,
];

impl HitResult {
    /// All result values except the obsolete legacy padding value.
    pub const ALL_TYPES: [HitResult; 17] = [
        HitResult::None,
        HitResult::Miss,
        HitResult::Meh,
        HitResult::Ok,
        HitResult::Good,
        HitResult::Great,
        HitResult::Perfect,
        HitResult::SmallTickMiss,
        HitResult::SmallTickHit,
        HitResult::LargeTickMiss,
        HitResult::LargeTickHit,
        HitResult::SmallBonus,
        HitResult::LargeBonus,
        HitResult::IgnoreMiss,
        HitResult::IgnoreHit,
        HitResult::ComboBreak,
        HitResult::SliderTailHit,
    ];

    /// Port of `HitResultExtensions.AffectsCombo`.
    pub fn affects_combo(self) -> bool {
        matches!(
            self,
            HitResult::Miss
                | HitResult::Meh
                | HitResult::Ok
                | HitResult::Good
                | HitResult::Great
                | HitResult::Perfect
                | HitResult::LargeTickHit
                | HitResult::LargeTickMiss
                | HitResult::LegacyComboIncrease
                | HitResult::ComboBreak
                | HitResult::SliderTailHit
        )
    }

    /// Port of `HitResultExtensions.IncreasesCombo`.
    pub fn increases_combo(self) -> bool {
        self.affects_combo() && self.is_hit()
    }

    /// Port of `HitResultExtensions.BreaksCombo`.
    pub fn breaks_combo(self) -> bool {
        self.affects_combo() && !self.is_hit()
    }

    /// Port of `HitResultExtensions.AffectsAccuracy`.
    pub fn affects_accuracy(self) -> bool {
        match self {
            HitResult::LegacyComboIncrease | HitResult::ComboBreak => false,
            _ => self.is_scorable() && !self.is_bonus(),
        }
    }

    /// Port of `HitResultExtensions.IsBasic`.
    pub fn is_basic(self) -> bool {
        match self {
            HitResult::LegacyComboIncrease | HitResult::ComboBreak => false,
            _ => self.is_scorable() && !self.is_tick() && !self.is_bonus(),
        }
    }

    /// Port of `HitResultExtensions.IsTick`.
    pub fn is_tick(self) -> bool {
        matches!(
            self,
            HitResult::LargeTickHit
                | HitResult::LargeTickMiss
                | HitResult::SmallTickHit
                | HitResult::SmallTickMiss
                | HitResult::SliderTailHit
        )
    }

    /// Port of `HitResultExtensions.IsBonus`.
    pub fn is_bonus(self) -> bool {
        matches!(self, HitResult::SmallBonus | HitResult::LargeBonus)
    }

    /// Port of `HitResultExtensions.IsMiss`.
    pub fn is_miss(self) -> bool {
        matches!(
            self,
            HitResult::IgnoreMiss
                | HitResult::Miss
                | HitResult::SmallTickMiss
                | HitResult::LargeTickMiss
                | HitResult::ComboBreak
        )
    }

    /// Port of `HitResultExtensions.IsHit`.
    pub fn is_hit(self) -> bool {
        !matches!(
            self,
            HitResult::None
                | HitResult::IgnoreMiss
                | HitResult::Miss
                | HitResult::SmallTickMiss
                | HitResult::LargeTickMiss
                | HitResult::ComboBreak
        )
    }

    /// Port of `HitResultExtensions.IsScorable`.
    pub fn is_scorable(self) -> bool {
        match self {
            HitResult::LegacyComboIncrease | HitResult::ComboBreak | HitResult::SliderTailHit => {
                true
            }
            _ => self >= HitResult::Miss && self < HitResult::IgnoreMiss,
        }
    }

    /// Port of `HitResultExtensions.IsValidHitResult`.
    pub fn is_valid_hit_result(self, min_result: HitResult, max_result: HitResult) -> bool {
        if self == HitResult::None {
            return false;
        }

        if self == min_result || self == max_result {
            return true;
        }

        debug_assert!(min_result <= max_result);
        self > min_result && self < max_result
    }

    /// Port of `HitResultExtensions.GetIndexForOrderedDisplay`.
    pub fn ordered_display_index(self) -> Option<usize> {
        DISPLAY_ORDER.iter().position(|&result| result == self)
    }

    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

impl fmt::Display for HitResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HitResult::None => "None",
            HitResult::Miss => "Miss",
            HitResult::Meh => "Meh",
            HitResult::Ok => "Ok",
            HitResult::Good => "Good",
            HitResult::Great => "Great",
            HitResult::Perfect => "Perfect",
            HitResult::SmallTickMiss => "SmallTickMiss",
            HitResult::SmallTickHit => "SmallTickHit",
            HitResult::LargeTickMiss => "LargeTickMiss",
            HitResult::LargeTickHit => "LargeTickHit",
            HitResult::SmallBonus => "SmallBonus",
            HitResult::LargeBonus => "LargeBonus",
            HitResult::IgnoreMiss => "IgnoreMiss",
            HitResult::IgnoreHit => "IgnoreHit",
            HitResult::ComboBreak => "ComboBreak",
            HitResult::SliderTailHit => "SliderTailHit",
            HitResult::LegacyComboIncrease => "LegacyComboIncrease",
        })
    }
}

/// Port of `HitResultExtensions.ValidateHitResultPair`.
///
/// Returns a description of the violated invariant, matching the conditions of
/// the C# guard clauses.
pub fn validate_hit_result_pair(
    max_result: HitResult,
    min_result: HitResult,
) -> Result<(), String> {
    if max_result == HitResult::None || !max_result.is_hit() {
        return Err(format!(
            "{max_result} is not a valid maximum judgement result."
        ));
    }

    if min_result == HitResult::None || min_result.is_hit() {
        return Err(format!(
            "{min_result} is not a valid minimum judgement result."
        ));
    }

    if max_result == HitResult::IgnoreHit
        && !matches!(min_result, HitResult::IgnoreMiss | HitResult::ComboBreak)
    {
        return Err(format!(
            "{min_result} is not a valid minimum result for a {max_result} judgement."
        ));
    }

    if max_result.is_bonus() && min_result != HitResult::IgnoreMiss {
        return Err(format!(
            "IgnoreMiss is the only valid minimum result for a {max_result} judgement."
        ));
    }

    if min_result == HitResult::IgnoreMiss {
        return Ok(());
    }

    if max_result == HitResult::SliderTailHit && min_result != HitResult::LargeTickMiss {
        return Err(format!(
            "LargeTickMiss is the only valid minimum result for a {max_result} judgement."
        ));
    }

    if max_result == HitResult::LargeTickHit && min_result != HitResult::LargeTickMiss {
        return Err(format!(
            "LargeTickMiss is the only valid minimum result for a {max_result} judgement."
        ));
    }

    if max_result == HitResult::SmallTickHit && min_result != HitResult::SmallTickMiss {
        return Err(format!(
            "SmallTickMiss is the only valid minimum result for a {max_result} judgement."
        ));
    }

    if max_result.is_basic() && min_result != HitResult::Miss {
        return Err(format!(
            "Miss is the only valid minimum result for a {max_result} judgement."
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combo_rules_match_the_csharp_extension() {
        assert!(HitResult::Miss.breaks_combo());
        assert!(!HitResult::Miss.increases_combo());
        assert!(HitResult::Great.increases_combo());
        assert!(HitResult::SliderTailHit.increases_combo());
        assert!(HitResult::LargeTickMiss.breaks_combo());
        assert!(!HitResult::SmallTickHit.affects_combo());
        assert!(!HitResult::None.affects_combo());
    }

    #[test]
    fn accuracy_basic_tick_and_bonus_rules_match() {
        assert!(HitResult::Great.affects_accuracy());
        assert!(HitResult::Great.is_basic());
        assert!(HitResult::LargeTickHit.affects_accuracy());
        assert!(!HitResult::LargeTickHit.is_basic());
        assert!(HitResult::LargeTickHit.is_tick());

        assert!(HitResult::LargeBonus.is_bonus());
        assert!(HitResult::LargeBonus.is_scorable());
        assert!(!HitResult::LargeBonus.affects_accuracy());
        assert!(!HitResult::LargeBonus.is_basic());

        assert!(HitResult::SliderTailHit.is_scorable());
        assert!(!HitResult::IgnoreMiss.is_scorable());
        assert!(HitResult::LegacyComboIncrease.is_scorable());
        assert!(!HitResult::LegacyComboIncrease.affects_accuracy());
    }

    #[test]
    fn hit_and_miss_predicates_match() {
        assert!(!HitResult::None.is_hit());
        assert!(!HitResult::None.is_miss());
        assert!(HitResult::Miss.is_miss());
        assert!(!HitResult::Miss.is_hit());
        assert!(HitResult::SmallTickMiss.is_miss());
        assert!(HitResult::LargeTickHit.is_hit());
        assert!(HitResult::IgnoreHit.is_hit());
        assert!(HitResult::IgnoreMiss.is_miss());
        assert!(HitResult::ComboBreak.is_miss());
    }

    #[test]
    fn display_order_matches_the_order_attributes() {
        assert_eq!(HitResult::Perfect.ordered_display_index(), Some(0));
        assert_eq!(HitResult::Miss.ordered_display_index(), Some(5));
        assert_eq!(HitResult::SliderTailHit.ordered_display_index(), Some(8));
        assert_eq!(HitResult::None.ordered_display_index(), Some(15));
        assert_eq!(
            HitResult::LegacyComboIncrease.ordered_display_index(),
            Some(17)
        );
    }
}
