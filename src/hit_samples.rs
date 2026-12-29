//! Port of the legacy hit-sample metadata.
//!
//! Sources:
//! - `osu.Game/Audio/HitSampleInfo.cs`
//! - `osu.Game/Rulesets/Objects/Legacy/ConvertHitObjectParser.cs`
//!   (`LegacyHitSampleInfo`, `FileHitSampleInfo`, `SampleBankInfo`,
//!   `readCustomSampleBanks`, `convertSoundType`)
//! - `osu.Game/Beatmaps/Legacy/LegacyHitSoundType.cs`

use std::path::Path;

use crate::beatmap::LegacySampleBank;
use crate::control_points::SampleControlPoint;

/// Port of `HitSampleInfo` plus the legacy-only fields used by the parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitSampleInfo {
    pub name: String,
    pub bank: String,
    pub suffix: Option<String>,
    pub volume: i32,
    pub editor_auto_bank: bool,
    pub use_beatmap_samples: bool,

    /// Port of `LegacyHitSampleInfo.CustomSampleBank`/`IsLayered`/`BankSpecified`.
    pub custom_sample_bank: i32,
    pub is_layered: bool,
    pub bank_specified: bool,

    /// Set only for `FileHitSampleInfo`.
    pub filename: Option<String>,
}

impl HitSampleInfo {
    pub const HIT_NORMAL: &'static str = "hitnormal";
    pub const HIT_WHISTLE: &'static str = "hitwhistle";
    pub const HIT_FINISH: &'static str = "hitfinish";
    pub const HIT_CLAP: &'static str = "hitclap";

    pub const BANK_NORMAL: &'static str = "normal";
    pub const BANK_SOFT: &'static str = "soft";
    pub const BANK_DRUM: &'static str = "drum";

    pub fn normal() -> Self {
        Self {
            name: Self::HIT_NORMAL.to_owned(),
            bank: Self::BANK_NORMAL.to_owned(),
            suffix: None,
            volume: 100,
            editor_auto_bank: true,
            use_beatmap_samples: false,
            custom_sample_bank: 0,
            is_layered: false,
            bank_specified: false,
            filename: None,
        }
    }

    /// Mirrors `new LegacyHitSampleInfo(...)`.
    pub fn legacy(
        name: &str,
        bank: Option<&str>,
        volume: i32,
        editor_auto_bank: bool,
        custom_sample_bank: i32,
        is_layered: bool,
    ) -> Self {
        Self {
            name: name.to_owned(),
            bank: bank.unwrap_or(Self::BANK_NORMAL).to_owned(),
            suffix: if custom_sample_bank >= 2 {
                Some(custom_sample_bank.to_string())
            } else {
                None
            },
            volume,
            editor_auto_bank,
            use_beatmap_samples: custom_sample_bank >= 1,
            custom_sample_bank,
            is_layered,
            bank_specified: bank.is_some_and(|value| !value.is_empty()),
            filename: None,
        }
    }

    /// Mirrors `new FileHitSampleInfo(filename, volume)`.
    pub fn file(filename: &str, volume: i32) -> Self {
        Self {
            name: Self::HIT_NORMAL.to_owned(),
            bank: Self::BANK_NORMAL.to_owned(),
            suffix: None,
            volume,
            editor_auto_bank: false,
            use_beatmap_samples: true,
            custom_sample_bank: 1,
            is_layered: false,
            bank_specified: true,
            filename: Some(filename.to_owned()),
        }
    }

    /// Port of `HitSampleInfo.LookupNames` / `FileHitSampleInfo.LookupNames`.
    pub fn lookup_names(&self) -> Vec<String> {
        let mut names = Vec::new();

        if let Some(filename) = &self.filename {
            if !filename.is_empty() {
                names.push(filename.clone());

                if let Some(stem) = Path::new(filename)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                {
                    if let Some(parent) = Path::new(filename).parent() {
                        let without_extension = if parent.as_os_str().is_empty() {
                            stem.to_owned()
                        } else {
                            parent.join(stem).to_string_lossy().into_owned()
                        };
                        names.push(without_extension);
                    }
                }
            }
        }

        if let Some(suffix) = &self.suffix {
            names.push(format!("Gameplay/{}-{}{}", self.bank, self.name, suffix));
        }

        names.push(format!("Gameplay/{}-{}", self.bank, self.name));
        names.push(format!("Gameplay/{}", self.name));
        names
    }
}

/// Port of `LegacyHitSoundType` flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct LegacyHitSoundType(pub u8);

impl LegacyHitSoundType {
    pub const NONE: Self = Self(0);
    pub const NORMAL: Self = Self(1);
    pub const WHISTLE: Self = Self(2);
    pub const FINISH: Self = Self(4);
    pub const CLAP: Self = Self(8);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// Port of the parser's `SampleBankInfo`.
#[derive(Clone, Debug)]
pub struct SampleBankInfo {
    pub filename: Option<String>,
    pub bank_for_normal: Option<String>,
    pub bank_for_additions: Option<String>,
    pub volume: i32,
    pub custom_sample_bank: i32,
    pub editor_auto_bank: bool,
}

impl Default for SampleBankInfo {
    fn default() -> Self {
        Self {
            filename: None,
            bank_for_normal: None,
            bank_for_additions: None,
            volume: 0,
            custom_sample_bank: 0,
            editor_auto_bank: true,
        }
    }
}

/// Mirrors `ConvertHitObjectParser.readCustomSampleBanks`.
pub fn read_custom_sample_banks(
    input: &str,
    bank_info: &mut SampleBankInfo,
    banks_only: bool,
) -> Result<(), String> {
    if input.is_empty() {
        return Ok(());
    }

    let split: Vec<&str> = input.split(':').collect();

    if split.len() < 2 {
        return Err("custom sample bank has too few fields".to_owned());
    }

    let bank = parse_int(split[0])?;
    let add_bank = parse_int(split[1])?;

    let bank = LegacySampleBank::from_i32(bank).unwrap_or(LegacySampleBank::Normal);
    let add_bank = LegacySampleBank::from_i32(add_bank).unwrap_or(LegacySampleBank::Normal);

    let mut string_bank = legacy_bank_name(bank);
    let mut string_add_bank = legacy_bank_name(add_bank);

    if string_bank == Some("none") {
        string_bank = None;
    }

    if string_add_bank == Some("none") {
        bank_info.editor_auto_bank = true;
        string_add_bank = None;
    } else {
        bank_info.editor_auto_bank = false;
    }

    bank_info.bank_for_normal = string_bank.map(str::to_owned);

    bank_info.bank_for_additions = if string_add_bank.is_none() {
        string_bank.map(str::to_owned)
    } else {
        string_add_bank.map(str::to_owned)
    };

    if banks_only {
        return Ok(());
    }

    if split.len() > 2 {
        bank_info.custom_sample_bank = parse_int(split[2])?;
    }

    if split.len() > 3 {
        bank_info.volume = parse_int(split[3])?.max(0);
    }

    if split.len() > 4 {
        bank_info.filename = Some(split[4].to_owned());
    }

    Ok(())
}

/// Mirrors `LegacySampleControlPoint.ApplyTo`.
///
/// The user-set sample bank, custom bank, and volume on a hit object take
/// priority; otherwise the sample control point supplies them.
pub fn apply_sample_control_point(
    sample: &HitSampleInfo,
    control_point: &SampleControlPoint,
) -> HitSampleInfo {
    if sample.filename.is_some() {
        let mut result = sample.clone();
        result.volume = if sample.volume > 0 {
            sample.volume
        } else {
            control_point.sample_volume
        };
        return result;
    }

    let custom_sample_bank = if sample.custom_sample_bank > 0 {
        sample.custom_sample_bank
    } else {
        control_point.custom_sample_bank
    };
    let volume = if sample.volume > 0 {
        sample.volume
    } else {
        control_point.sample_volume
    };
    let bank = if sample.bank_specified {
        sample.bank.clone()
    } else {
        control_point.sample_bank.clone()
    };

    let mut result = sample.clone();
    result.custom_sample_bank = custom_sample_bank;
    result.volume = volume;
    result.bank = bank;
    result.suffix = if custom_sample_bank >= 2 {
        Some(custom_sample_bank.to_string())
    } else {
        None
    };
    result.use_beatmap_samples = custom_sample_bank >= 1;
    result.bank_specified = !result.bank.is_empty();
    result
}

/// Mirrors `ConvertHitObjectParser.convertSoundType`.
pub fn convert_sound_type(
    sound_type: LegacyHitSoundType,
    bank_info: &SampleBankInfo,
) -> Vec<HitSampleInfo> {
    let mut samples = Vec::new();

    if bank_info.filename.as_deref().is_none_or(str::is_empty) {
        let is_layered = sound_type != LegacyHitSoundType::NONE
            && !sound_type.contains(LegacyHitSoundType::NORMAL);

        samples.push(HitSampleInfo::legacy(
            HitSampleInfo::HIT_NORMAL,
            bank_info.bank_for_normal.as_deref(),
            bank_info.volume,
            true,
            bank_info.custom_sample_bank,
            is_layered,
        ));
    } else {
        samples.push(HitSampleInfo::file(
            bank_info.filename.as_deref().unwrap_or_default(),
            bank_info.volume,
        ));
    }

    if sound_type.contains(LegacyHitSoundType::FINISH) {
        samples.push(HitSampleInfo::legacy(
            HitSampleInfo::HIT_FINISH,
            bank_info.bank_for_additions.as_deref(),
            bank_info.volume,
            bank_info.editor_auto_bank,
            bank_info.custom_sample_bank,
            false,
        ));
    }

    if sound_type.contains(LegacyHitSoundType::WHISTLE) {
        samples.push(HitSampleInfo::legacy(
            HitSampleInfo::HIT_WHISTLE,
            bank_info.bank_for_additions.as_deref(),
            bank_info.volume,
            bank_info.editor_auto_bank,
            bank_info.custom_sample_bank,
            false,
        ));
    }

    if sound_type.contains(LegacyHitSoundType::CLAP) {
        samples.push(HitSampleInfo::legacy(
            HitSampleInfo::HIT_CLAP,
            bank_info.bank_for_additions.as_deref(),
            bank_info.volume,
            bank_info.editor_auto_bank,
            bank_info.custom_sample_bank,
            false,
        ));
    }

    samples
}

fn legacy_bank_name(bank: LegacySampleBank) -> Option<&'static str> {
    match bank {
        LegacySampleBank::None => Some("none"),
        LegacySampleBank::Normal => Some("normal"),
        LegacySampleBank::Soft => Some("soft"),
        LegacySampleBank::Drum => Some("drum"),
    }
}

fn parse_int(value: &str) -> Result<i32, String> {
    value
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid integer {value:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beatmap::LegacySampleBank;

    #[test]
    fn legacy_sample_suffix_and_lookup_follow_csharp_rules() {
        let sample = HitSampleInfo::legacy(HitSampleInfo::HIT_NORMAL, None, 80, true, 2, false);

        assert_eq!(sample.bank, "normal");
        assert_eq!(sample.suffix.as_deref(), Some("2"));
        assert!(sample.use_beatmap_samples);
        assert!(!sample.bank_specified);
        assert_eq!(
            sample.lookup_names(),
            vec![
                "Gameplay/normal-hitnormal2",
                "Gameplay/normal-hitnormal",
                "Gameplay/hitnormal",
            ]
        );
    }

    #[test]
    fn file_samples_are_looked_up_before_generic_names() {
        let sample = HitSampleInfo::file("custom.wav", 70);

        assert!(sample.bank_specified);
        assert!(sample.use_beatmap_samples);
        assert_eq!(sample.editor_auto_bank, false);
        assert_eq!(
            sample.lookup_names(),
            vec![
                "custom.wav",
                "custom",
                "Gameplay/normal-hitnormal",
                "Gameplay/hitnormal",
            ]
        );
    }

    #[test]
    fn custom_sample_banks_apply_editor_auto_bank_and_volume_rules() {
        let mut info = SampleBankInfo::default();
        read_custom_sample_banks("2:0:3:120:custom.wav", &mut info, false).unwrap();

        assert_eq!(info.bank_for_normal.as_deref(), Some("soft"));
        assert_eq!(info.bank_for_additions.as_deref(), Some("soft"));
        assert!(info.editor_auto_bank);
        assert_eq!(info.custom_sample_bank, 3);
        assert_eq!(info.volume, 120);
        assert_eq!(info.filename.as_deref(), Some("custom.wav"));

        let samples = convert_sound_type(
            LegacyHitSoundType(LegacyHitSoundType::NORMAL.0 | LegacyHitSoundType::CLAP.0),
            &info,
        );

        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].filename.as_deref(), Some("custom.wav"));
        assert_eq!(samples[1].name, HitSampleInfo::HIT_CLAP);
        assert_eq!(samples[1].bank, "soft");
        assert!(samples[1].editor_auto_bank);
    }

    #[test]
    fn a_none_addition_bank_uses_the_normal_bank() {
        let mut info = SampleBankInfo::default();
        read_custom_sample_banks("3:0", &mut info, true).unwrap();

        assert_eq!(info.bank_for_normal.as_deref(), Some("drum"));
        assert_eq!(info.bank_for_additions.as_deref(), Some("drum"));
        assert!(info.editor_auto_bank);
        assert_eq!(LegacySampleBank::Drum.sample_bank_name(), "drum");
    }
}
