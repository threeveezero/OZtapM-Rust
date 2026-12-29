//! Gameplay mod state used by the native client.
//!
//! The rate bounds and fail conditions mirror the lazer mods:
//! `ModDoubleTime`/`ModHalfTime` (`SpeedChange` 0.5..2.0), `ModNoFail`,
//! `ModSuddenDeath`, and `ModPerfect`. Auto is represented by the client's
//! play mode rather than a gameplay mod here.

pub const MIN_RATE: f64 = 0.5;
pub const MAX_RATE: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameplayMods {
    pub no_fail: bool,
    pub sudden_death: bool,
    pub perfect: bool,
    /// Map-time speed multiplier (DT 1.5x, HT 0.75x, or a custom value).
    pub rate: f64,
}

impl Default for GameplayMods {
    fn default() -> Self {
        Self {
            no_fail: false,
            sudden_death: false,
            perfect: false,
            rate: 1.0,
        }
    }
}

impl GameplayMods {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.no_fail && (self.sudden_death || self.perfect) {
            return Err("No Fail is incompatible with Sudden Death / Perfect");
        }

        if self.sudden_death && self.perfect {
            return Err("Sudden Death and Perfect are incompatible");
        }

        if !self.rate.is_finite() || self.rate < MIN_RATE || self.rate > MAX_RATE {
            return Err("rate must be between 0.50 and 2.00");
        }

        Ok(())
    }

    pub fn fail_mods_label(&self) -> String {
        let mut labels = Vec::new();

        if self.no_fail {
            labels.push("NF");
        }
        if self.sudden_death {
            labels.push("SD");
        }
        if self.perfect {
            labels.push("PF");
        }

        labels.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mods_are_valid() {
        let mods = GameplayMods::default();

        assert!(mods.validate().is_ok());
        assert_eq!(mods.rate, 1.0);
        assert!(mods.fail_mods_label().is_empty());
    }

    #[test]
    fn no_fail_badly_combines_with_other_fail_mods() {
        let mut mods = GameplayMods::default();
        mods.no_fail = true;
        assert!(mods.validate().is_ok());

        mods.sudden_death = true;
        assert!(mods.validate().is_err());

        mods.sudden_death = false;
        mods.perfect = true;
        assert!(mods.validate().is_err());
    }

    #[test]
    fn sudden_death_and_perfect_are_incompatible() {
        let mods = GameplayMods {
            sudden_death: true,
            perfect: true,
            ..GameplayMods::default()
        };

        assert!(mods.validate().is_err());
    }

    #[test]
    fn rate_is_bounded() {
        assert!(GameplayMods {
            rate: MIN_RATE,
            ..GameplayMods::default()
        }
        .validate()
        .is_ok());
        assert!(GameplayMods {
            rate: MAX_RATE,
            ..GameplayMods::default()
        }
        .validate()
        .is_ok());
        assert!(GameplayMods {
            rate: 0.49,
            ..GameplayMods::default()
        }
        .validate()
        .is_err());
        assert!(GameplayMods {
            rate: 2.01,
            ..GameplayMods::default()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn fail_labels_are_in_display_order() {
        assert_eq!(
            GameplayMods {
                no_fail: true,
                ..GameplayMods::default()
            }
            .fail_mods_label(),
            "NF"
        );
        assert_eq!(
            GameplayMods {
                sudden_death: true,
                ..GameplayMods::default()
            }
            .fail_mods_label(),
            "SD"
        );
        assert_eq!(
            GameplayMods {
                perfect: true,
                ..GameplayMods::default()
            }
            .fail_mods_label(),
            "PF"
        );
    }
}
