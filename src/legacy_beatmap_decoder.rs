//! Port of `osu.Game/Beatmaps/Formats/LegacyBeatmapDecoder.cs`.
//!
//! Metadata, difficulty, events/breaks, timing/control points, and hit-object
//! parsing/default application are ported. Raw hit-object lines are retained in
//! addition to the parsed objects for diagnostics and lossless fallback.

use std::collections::HashSet;

use crate::beatmap::{
    Beatmap, BeatmapDifficulty, BreakPeriod, CountdownType, LegacySampleBank, Ruleset,
};
use crate::control_points::{
    DifficultyControlPoint, EffectControlPoint, SampleControlPoint, TimeSignature,
    TimingControlPoint,
};
use crate::hit_object_defaults::{apply_defaults_and_samples, post_process_breaks};
use crate::legacy_hit_object_parser::LegacyHitObjectParser;

pub const LATEST_VERSION: i32 = 14;
pub const EARLY_VERSION_TIMING_OFFSET: i32 = 24;
pub const CONTROL_POINT_LENIENCY: f64 = 5.0;
pub const MAX_MANIA_KEY_COUNT: i32 = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Section {
    General,
    Editor,
    Metadata,
    Difficulty,
    Events,
    TimingPoints,
    Colours,
    HitObjects,
    Variables,
    Fonts,
    CatchTheBeat,
    Mania,
}

impl Section {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "General" => Self::General,
            "Editor" => Self::Editor,
            "Metadata" => Self::Metadata,
            "Difficulty" => Self::Difficulty,
            "Events" => Self::Events,
            "TimingPoints" => Self::TimingPoints,
            "Colours" => Self::Colours,
            "HitObjects" => Self::HitObjects,
            "Variables" => Self::Variables,
            "Fonts" => Self::Fonts,
            "CatchTheBeat" => Self::CatchTheBeat,
            "Mania" => Self::Mania,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum ControlPointKind {
    Timing,
    Difficulty,
    Effect,
    Sample,
}

enum ControlPointValue {
    Timing(TimingControlPoint),
    Difficulty(DifficultyControlPoint),
    Effect(EffectControlPoint),
    Sample(SampleControlPoint),
}

impl ControlPointValue {
    fn kind(&self) -> ControlPointKind {
        match self {
            Self::Timing(_) => ControlPointKind::Timing,
            Self::Difficulty(_) => ControlPointKind::Difficulty,
            Self::Effect(_) => ControlPointKind::Effect,
            Self::Sample(_) => ControlPointKind::Sample,
        }
    }
}

/// Stateful legacy beatmap decoder.
///
/// The struct owns per-line diagnostics (the C# decoder logs and continues on
/// line errors) and the pending-control-point state used to combine multiple
/// timing lines at the same timestamp.
pub struct LegacyBeatmapDecoder {
    format_version: i32,
    apply_offsets: bool,
    default_sample_bank: LegacySampleBank,
    default_sample_volume: i32,
    has_approach_rate: bool,
    pending_control_points: Vec<ControlPointValue>,
    pending_control_point_types: HashSet<ControlPointKind>,
    pending_control_points_time: f64,
    errors: Vec<String>,
}

impl Default for LegacyBeatmapDecoder {
    fn default() -> Self {
        Self {
            format_version: LATEST_VERSION,
            apply_offsets: true,
            default_sample_bank: LegacySampleBank::None,
            default_sample_volume: 100,
            has_approach_rate: false,
            pending_control_points: Vec::new(),
            pending_control_point_types: HashSet::new(),
            pending_control_points_time: 0.0,
            errors: Vec::new(),
        }
    }
}

impl LegacyBeatmapDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_apply_offsets(&mut self, value: bool) {
        self.apply_offsets = value;
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Port of `ParseStreamInto`. Header version discovery happens before the
    /// loop, matching the C# decoder factory which selects the decoder before
    /// reading the file.
    pub fn decode(&mut self, input: &str) -> Beatmap {
        self.errors.clear();
        self.pending_control_points.clear();
        self.pending_control_point_types.clear();
        self.pending_control_points_time = 0.0;
        self.default_sample_bank = LegacySampleBank::None;
        self.default_sample_volume = 100;
        self.has_approach_rate = false;

        let input = input.strip_prefix('\u{feff}').unwrap_or(input);

        let mut format_version = LATEST_VERSION;
        for line in input.lines().take(8) {
            if let Some(version) = parse_format_header(line) {
                format_version = version;
                break;
            }
        }

        self.format_version = format_version;
        let offset = if self.apply_offsets && format_version < 5 {
            EARLY_VERSION_TIMING_OFFSET as f64
        } else {
            0.0
        };

        let mut beatmap = Beatmap::default();
        beatmap.format_version = format_version;
        beatmap.ruleset = Ruleset::Osu;
        beatmap.widescreen_storyboard = false;

        let mut hit_object_parser = LegacyHitObjectParser::new(offset, format_version);
        let mut section = Section::General;
        let mut line_number = 0usize;

        for mut line in input.lines() {
            line_number += 1;

            if should_skip_line(line) {
                continue;
            }

            if !matches!(section, Section::Metadata) {
                line = strip_comments(line);
            }

            line = line.trim_end();

            if line.starts_with('[') && line.ends_with(']') {
                let name = &line[1..line.len() - 1];

                if let Some(parsed) = Section::from_name(name) {
                    section = parsed;
                } else {
                    self.errors
                        .push(format!("line {line_number}: unknown section [{name}]"));
                }

                continue;
            }

            if parse_format_header(line).is_some() {
                continue;
            }

            let result = match section {
                Section::General => self.handle_general(line, &mut beatmap, offset),
                Section::Editor => Ok(()),
                Section::Metadata => self.handle_metadata(line, &mut beatmap),
                Section::Difficulty => self.handle_difficulty(line, &mut beatmap),
                Section::Events => self.handle_event(line, &mut beatmap, offset),
                Section::TimingPoints => self.handle_timing_point(line, &mut beatmap, offset),
                Section::HitObjects => {
                    beatmap.hit_object_lines.push(line.to_owned());

                    match hit_object_parser.parse_line(line) {
                        Ok(object) => {
                            beatmap.hit_objects.push(object);
                            Ok(())
                        }
                        Err(error) => Err(format!("hit object: {error}")),
                    }
                }
                Section::Colours
                | Section::Variables
                | Section::Fonts
                | Section::CatchTheBeat
                | Section::Mania => Ok(()),
            };

            if let Err(error) = result {
                self.errors.push(format!("line {line_number}: {error}"));
            }
        }

        apply_difficulty_restrictions(&mut beatmap.difficulty, beatmap.ruleset);
        self.flush_pending_points(&mut beatmap);
        beatmap.breaks.sort_by(|a, b| a.start.total_cmp(&b.start));

        // Stable sort; C# uses OrderBy to preserve parse order for equal times.
        beatmap
            .hit_objects
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));

        post_process_breaks(&mut beatmap);

        {
            let Beatmap {
                hit_objects,
                control_point_info,
                difficulty,
                ..
            } = &mut beatmap;

            for object in hit_objects {
                apply_defaults_and_samples(object, control_point_info, difficulty);
            }
        }

        beatmap
    }

    fn handle_general(
        &mut self,
        line: &str,
        beatmap: &mut Beatmap,
        offset: f64,
    ) -> Result<(), String> {
        let (key, value) = split_key_val(line);

        match key {
            "AudioFilename" => beatmap.metadata.audio_file = to_standardised_path(value),
            "AudioLeadIn" => beatmap.audio_lead_in = parse_i32(value)?,
            "PreviewTime" => {
                let time = parse_i32(value)?;
                beatmap.metadata.preview_time = if time == -1 {
                    time
                } else {
                    time + offset as i32
                };
            }
            "SampleSet" => {
                self.default_sample_bank = LegacySampleBank::from_name(value)
                    .ok_or_else(|| format!("invalid sample set {value:?}"))?;
            }
            "SampleVolume" => self.default_sample_volume = parse_i32(value)?,
            "StackLeniency" => beatmap.stack_leniency = parse_f32(value)?,
            "Mode" => {
                let mode = parse_i32(value)?;
                beatmap.ruleset = Ruleset::from_online_id(mode)
                    .ok_or_else(|| format!("ruleset is not available locally: {mode}"))?;
            }
            "LetterboxInBreaks" => beatmap.letterbox_in_breaks = parse_i32(value)? == 1,
            "SpecialStyle" => beatmap.special_style = parse_i32(value)? == 1,
            "WidescreenStoryboard" => beatmap.widescreen_storyboard = parse_i32(value)? == 1,
            "EpilepsyWarning" => beatmap.epilepsy_warning = parse_i32(value)? == 1,
            "SamplesMatchPlaybackRate" => {
                beatmap.samples_match_playback_rate = parse_i32(value)? == 1
            }
            "Countdown" => {
                beatmap.countdown = CountdownType::from_name(value)
                    .ok_or_else(|| format!("invalid countdown type {value:?}"))?;
            }
            "CountdownOffset" => beatmap.countdown_offset = parse_i32(value)?,
            _ => {}
        }

        Ok(())
    }

    fn handle_metadata(&mut self, line: &str, beatmap: &mut Beatmap) -> Result<(), String> {
        let (key, value) = split_key_val(line);

        match key {
            "Title" => beatmap.metadata.title = value.to_owned(),
            "TitleUnicode" => beatmap.metadata.title_unicode = value.to_owned(),
            "Artist" => beatmap.metadata.artist = value.to_owned(),
            "ArtistUnicode" => beatmap.metadata.artist_unicode = value.to_owned(),
            "Creator" => beatmap.metadata.creator = value.to_owned(),
            "Version" => beatmap.metadata.version = value.to_owned(),
            "Source" => beatmap.metadata.source = value.to_owned(),
            "Tags" => beatmap.metadata.tags = value.to_owned(),
            "BeatmapID" => beatmap.metadata.beatmap_id = parse_i32(value)?,
            "BeatmapSetID" => beatmap.metadata.beatmap_set_id = parse_i32(value)?,
            _ => {}
        }

        Ok(())
    }

    fn handle_difficulty(&mut self, line: &str, beatmap: &mut Beatmap) -> Result<(), String> {
        let (key, value) = split_key_val(line);
        let difficulty = &mut beatmap.difficulty;

        match key {
            "HPDrainRate" => difficulty.drain_rate = parse_f32(value)?,
            "CircleSize" => difficulty.circle_size = parse_f32(value)?,
            "OverallDifficulty" => {
                difficulty.overall_difficulty = parse_f32(value)?;

                if !self.has_approach_rate {
                    difficulty.approach_rate = difficulty.overall_difficulty;
                }
            }
            "ApproachRate" => {
                difficulty.approach_rate = parse_f32(value)?;
                self.has_approach_rate = true;
            }
            "SliderMultiplier" => difficulty.slider_multiplier = parse_f64(value)?,
            "SliderTickRate" => difficulty.slider_tick_rate = parse_f64(value)?,
            _ => {}
        }

        Ok(())
    }

    fn handle_event(
        &mut self,
        line: &str,
        beatmap: &mut Beatmap,
        offset: f64,
    ) -> Result<(), String> {
        let split: Vec<&str> = line.split(',').collect();
        let Some(event_type) = parse_event_type(split.first().copied().unwrap_or("")) else {
            return Ok(());
        };

        match event_type {
            0 => {
                let filename = split
                    .get(2)
                    .ok_or_else(|| "background event has no filename".to_owned())?;
                beatmap.metadata.background_file = clean_filename(filename);
            }
            1 => {
                let filename = split
                    .get(2)
                    .ok_or_else(|| "video event has no filename".to_owned())?;
                let filename = clean_filename(filename);

                if !is_video_filename(&filename) {
                    beatmap.metadata.background_file = filename;
                }
            }
            2 => {
                let start = parse_f64(
                    split
                        .get(1)
                        .ok_or_else(|| "break event has no start time".to_owned())?
                        .trim(),
                )?;
                let end = parse_f64(
                    split
                        .get(2)
                        .ok_or_else(|| "break event has no end time".to_owned())?
                        .trim(),
                )?;
                let start = start + offset;
                let end = end + offset;

                beatmap.breaks.push(BreakPeriod::new(start, start.max(end)));
            }
            4 => {
                if beatmap.metadata.background_file.is_empty() {
                    if let Some(filename) = split.get(3) {
                        beatmap.metadata.background_file = clean_filename(filename);
                    }
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_timing_point(
        &mut self,
        line: &str,
        beatmap: &mut Beatmap,
        offset: f64,
    ) -> Result<(), String> {
        let split: Vec<&str> = line.split(',').collect();

        if split.len() < 2 {
            return Err("timing point has too few fields".to_owned());
        }

        let time = parse_f64(split[0].trim())? + offset;
        let beat_length = parse_f64_allow_nan(split[1].trim())?;

        let speed_multiplier = if beat_length < 0.0 {
            100.0 / -beat_length
        } else {
            1.0
        };

        let time_signature = if split.len() >= 3 {
            let value = split[2].trim();

            if value.is_empty() {
                return Err("timing point has an empty time signature".to_owned());
            }

            if value.as_bytes()[0] == b'0' {
                TimeSignature::SIMPLE_QUADRUPLE
            } else {
                TimeSignature::new(parse_i32(value)?)
                    .ok_or_else(|| "timing point has an invalid time signature".to_owned())?
            }
        } else {
            TimeSignature::SIMPLE_QUADRUPLE
        };

        let sample_bank_name = if split.len() >= 4 {
            let sample_bank = parse_i32(split[3].trim())?;
            sample_bank_name_from_id(sample_bank)
        } else {
            self.default_sample_bank.sample_bank_name().to_owned()
        };

        let custom_sample_bank = if split.len() >= 5 {
            parse_i32(split[4].trim())?
        } else {
            0
        };

        let sample_volume = if split.len() >= 6 {
            parse_i32(split[5].trim())?
        } else {
            self.default_sample_volume
        };

        let timing_change = if split.len() >= 7 {
            let value = split[6].trim();

            if value.is_empty() {
                return Err("timing point has an empty timing-change field".to_owned());
            }

            value.as_bytes()[0] == b'1'
        } else {
            true
        };

        let (kiai_mode, omit_first_bar_line) = if split.len() >= 8 {
            let flags = parse_i32(split[7].trim())?;
            ((flags & 1) != 0, (flags & 8) != 0)
        } else {
            (false, false)
        };

        if timing_change {
            if beat_length.is_nan() {
                return Err("Beat length cannot be NaN in a timing control point".to_owned());
            }

            let mut point = TimingControlPoint::new(time, beat_length);
            point.time_signature = time_signature;
            point.omit_first_bar_line = omit_first_bar_line;

            self.add_control_point(beatmap, time, ControlPointValue::Timing(point), true);
        }

        self.add_control_point(
            beatmap,
            time,
            ControlPointValue::Difficulty(DifficultyControlPoint {
                time,
                slider_velocity: speed_multiplier,
                generate_ticks: !beat_length.is_nan(),
            }),
            timing_change,
        );

        let scroll_speed = if matches!(beatmap.ruleset, Ruleset::Taiko | Ruleset::Mania) {
            speed_multiplier
        } else {
            1.0
        };

        self.add_control_point(
            beatmap,
            time,
            ControlPointValue::Effect(EffectControlPoint {
                time,
                scroll_speed,
                kiai_mode,
            }),
            timing_change,
        );

        self.add_control_point(
            beatmap,
            time,
            ControlPointValue::Sample(SampleControlPoint {
                time,
                sample_bank: sample_bank_name,
                sample_volume,
                custom_sample_bank,
            }),
            timing_change,
        );

        Ok(())
    }

    fn add_control_point(
        &mut self,
        beatmap: &mut Beatmap,
        time: f64,
        point: ControlPointValue,
        timing_change: bool,
    ) {
        if time != self.pending_control_points_time {
            self.flush_pending_points(beatmap);
        }

        if timing_change {
            self.pending_control_points.insert(0, point);
        } else {
            self.pending_control_points.push(point);
        }

        self.pending_control_points_time = time;
    }

    fn flush_pending_points(&mut self, beatmap: &mut Beatmap) {
        for point in self.pending_control_points.iter().rev() {
            if !self.pending_control_point_types.insert(point.kind()) {
                continue;
            }

            match point {
                ControlPointValue::Timing(value) => beatmap.control_point_info.add_timing(*value),
                ControlPointValue::Difficulty(value) => {
                    beatmap.control_point_info.add_difficulty(*value)
                }
                ControlPointValue::Effect(value) => beatmap.control_point_info.add_effect(*value),
                ControlPointValue::Sample(value) => {
                    beatmap.control_point_info.add_sample(value.clone())
                }
            }
        }

        self.pending_control_points.clear();
        self.pending_control_point_types.clear();
    }
}

fn parse_format_header(line: &str) -> Option<i32> {
    line.trim()
        .strip_prefix("osu file format v")
        .and_then(|value| value.trim().parse::<i32>().ok())
}

fn should_skip_line(line: &str) -> bool {
    line.trim().is_empty() || line.trim_start().starts_with("//")
}

fn strip_comments(line: &str) -> &str {
    match line.find("//") {
        Some(index) if index > 0 => &line[..index],
        _ => line,
    }
}

fn split_key_val(line: &str) -> (&str, &str) {
    let mut split = line.splitn(2, ':');
    let key = split.next().unwrap_or("").trim();
    let value = split.next().unwrap_or("").trim();
    (key, value)
}

fn parse_i32(value: &str) -> Result<i32, String> {
    value
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid integer {value:?}"))
}

fn parse_f32(value: &str) -> Result<f32, String> {
    value
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid float {value:?}"))
}

fn parse_f64(value: &str) -> Result<f64, String> {
    value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid double {value:?}"))
}

fn parse_f64_allow_nan(value: &str) -> Result<f64, String> {
    parse_f64(value)
}

fn parse_event_type(value: &str) -> Option<i32> {
    let value = value.trim();

    if let Ok(number) = value.parse::<i32>() {
        return Some(number);
    }

    Some(match value.to_ascii_lowercase().as_str() {
        "background" => 0,
        "video" => 1,
        "break" => 2,
        "colour" => 3,
        "sprite" => 4,
        "sample" => 5,
        "animation" => 6,
        _ => return None,
    })
}

fn sample_bank_name_from_id(value: i32) -> String {
    match value {
        0 | 1 => "normal".to_owned(),
        2 => "soft".to_owned(),
        3 => "drum".to_owned(),
        other => other.to_string(),
    }
}

fn to_standardised_path(path: &str) -> String {
    path.replace('\\', "/")
}

fn clean_filename(path: &str) -> String {
    let path = path.replace("\\\\", "\\");
    let path = path.trim_matches('"');
    to_standardised_path(path)
}

fn is_video_filename(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();

    [".mp4", ".mov", ".avi", ".flv", ".mpg", ".wmv", ".m4v"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

fn apply_difficulty_restrictions(difficulty: &mut BeatmapDifficulty, ruleset: Ruleset) {
    difficulty.drain_rate = difficulty.drain_rate.clamp(0.0, 10.0);
    difficulty.circle_size = if ruleset == Ruleset::Mania {
        difficulty
            .circle_size
            .clamp(1.0, MAX_MANIA_KEY_COUNT as f32)
    } else {
        difficulty.circle_size.clamp(0.0, 10.0)
    };
    difficulty.overall_difficulty = difficulty.overall_difficulty.clamp(0.0, 10.0);
    difficulty.approach_rate = difficulty.approach_rate.clamp(0.0, 10.0);
    difficulty.slider_multiplier = difficulty.slider_multiplier.clamp(0.4, 3.6);
    difficulty.slider_tick_rate = difficulty.slider_tick_rate.clamp(0.5, 8.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"osu file format v14

[General]
AudioFilename: audio.mp3
AudioLeadIn: 0
PreviewTime: 12345
SampleSet: Normal
SampleVolume: 80
StackLeniency: 0.7
Mode: 3
LetterboxInBreaks: 1
WidescreenStoryboard: 1
EpilepsyWarning: 1

[Metadata]
Title:Test Title
TitleUnicode:テスト
Artist:Test Artist
ArtistUnicode:アーティスト
Creator:Mapper
Version:Insane
Source:Source
Tags:a b c
BeatmapID:123
BeatmapSetID:456

[Difficulty]
HPDrainRate:8
CircleSize:19
OverallDifficulty:8.5
SliderMultiplier:1.8
SliderTickRate:1.2

[Events]
0,0,"background.jpg",0,0
2,1000,2000
4,0,0,"extra.png",0,0

[TimingPoints]
1000,500,4,2,0,80,1,9
2000,-50,4,3,0,70,0,1
3000,250,3,1,1,90,1,0

[HitObjects]
256,192,1000,1,0,0:0:0:0:
"#;

    #[test]
    fn decodes_metadata_difficulty_and_events() {
        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(SAMPLE);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        assert_eq!(beatmap.format_version, 14);
        assert_eq!(beatmap.ruleset, Ruleset::Mania);
        assert_eq!(beatmap.metadata.title, "Test Title");
        assert_eq!(beatmap.metadata.title_unicode, "テスト");
        assert_eq!(beatmap.metadata.creator, "Mapper");
        assert_eq!(beatmap.metadata.version, "Insane");
        assert_eq!(beatmap.metadata.beatmap_id, 123);
        assert_eq!(beatmap.metadata.beatmap_set_id, 456);
        assert_eq!(beatmap.metadata.preview_time, 12345);
        assert_eq!(beatmap.metadata.audio_file, "audio.mp3");
        assert_eq!(beatmap.metadata.background_file, "background.jpg");
        assert_eq!(beatmap.breaks, vec![BreakPeriod::new(1000.0, 2000.0)]);
        assert_eq!(beatmap.audio_lead_in, 0);
        assert!(beatmap.letterbox_in_breaks);
        assert!(beatmap.epilepsy_warning);
        assert!(beatmap.widescreen_storyboard);
        assert!(!beatmap.samples_match_playback_rate);

        // The 19-key value is clamped to the mania maximum.
        assert_eq!(beatmap.difficulty.circle_size, 18.0);
        assert_eq!(beatmap.difficulty.overall_difficulty, 8.5);
        assert_eq!(beatmap.difficulty.approach_rate, 8.5);
        assert_eq!(beatmap.difficulty.slider_multiplier, 1.8);
        assert_eq!(beatmap.difficulty.slider_tick_rate, 1.2);
        assert_eq!(beatmap.hit_object_lines.len(), 1);
        assert_eq!(beatmap.hit_objects.len(), 1);

        let hit_object = &beatmap.hit_objects[0];
        assert_eq!(
            hit_object.kind,
            crate::hit_objects::ConvertHitObjectKind::Circle
        );
        assert_eq!(hit_object.start_time, 1000.0);
        assert_eq!(hit_object.duration, 0.0);
        assert!(hit_object.new_combo);
        assert!(hit_object.kiai);
        assert_eq!(hit_object.samples[0].bank, "soft");
        assert_eq!(hit_object.samples[0].volume, 80);
    }

    #[test]
    fn decodes_timing_control_points() {
        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(SAMPLE);
        let points = &beatmap.control_point_info;

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );

        assert_eq!(points.timing_points().len(), 2);
        assert_eq!(points.timing_points()[0].time, 1000.0);
        assert_eq!(points.timing_points()[0].beat_length, 500.0);
        assert_eq!(points.timing_points()[0].time_signature.numerator, 4);
        assert_eq!(points.timing_points()[1].time, 3000.0);
        assert_eq!(points.timing_points()[1].time_signature.numerator, 3);

        assert_eq!(points.timing_point_at(999.0).time, 1000.0);
        assert_eq!(points.timing_point_at(1000.0).beat_length, 500.0);
        assert_eq!(points.timing_point_at(3000.0).beat_length, 250.0);

        // 2000 has an inherited point with -50 beat length -> 2x slider velocity.
        assert_eq!(points.difficulty_point_at(2000.0).slider_velocity, 2.0);
        assert!(points.difficulty_point_at(2000.0).generate_ticks);

        // Mania uses the effect point for scroll speed.
        assert_eq!(points.effect_point_at(1000.0).kiai_mode, true);
        assert_eq!(points.effect_point_at(1000.0).scroll_speed, 1.0);
        assert_eq!(points.effect_point_at(2000.0).scroll_speed, 2.0);
        assert_eq!(points.effect_point_at(1000.0).kiai_mode, true);
        assert!(!points.effect_point_at(3000.0).kiai_mode);

        assert_eq!(points.sample_point_at(1000.0).sample_bank, "soft");
        assert_eq!(points.sample_point_at(1000.0).sample_volume, 80);
        assert_eq!(points.sample_point_at(2000.0).sample_bank, "drum");
        assert_eq!(points.sample_point_at(2000.0).sample_volume, 70);
        assert_eq!(points.sample_point_at(3000.0).sample_bank, "normal");
        assert_eq!(points.sample_point_at(3000.0).sample_volume, 90);
        assert_eq!(points.sample_point_at(3000.0).custom_sample_bank, 1);
    }

    #[test]
    fn early_versions_apply_the_24ms_timing_offset() {
        let input = r#"osu file format v4

[General]
PreviewTime: 1000
Mode: 0

[TimingPoints]
100,500

[Events]
2,200,300
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        assert_eq!(beatmap.metadata.preview_time, 1024);
        assert_eq!(beatmap.control_point_info.timing_points()[0].time, 124.0);
        assert_eq!(beatmap.breaks, vec![BreakPeriod::new(224.0, 324.0)]);
    }

    #[test]
    fn standard_effect_points_do_not_use_slider_velocity_for_scroll_speed() {
        let input = r#"osu file format v14

[General]
Mode: 0

[TimingPoints]
1000,-50
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        assert_eq!(
            beatmap
                .control_point_info
                .effect_point_at(1000.0)
                .scroll_speed,
            1.0
        );
        assert_eq!(
            beatmap
                .control_point_info
                .difficulty_point_at(1000.0)
                .slider_velocity,
            2.0
        );
    }

    #[test]
    fn slider_duration_and_samples_are_applied() {
        let input = r#"osu file format v14

[General]
Mode: 0

[Difficulty]
SliderMultiplier: 1.4
SliderTickRate: 1

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
256,192,1000,2,0,L|356:192,1,100
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        assert_eq!(beatmap.hit_objects.len(), 1);

        let slider = &beatmap.hit_objects[0];
        let expected_velocity = 100.0 * 1.4 / 500.0;
        let expected_duration = 100.0 / expected_velocity;

        assert!((slider.duration - expected_duration).abs() < 1e-9);

        let crate::hit_objects::ConvertHitObjectKind::Slider {
            velocity,
            slider_velocity_multiplier,
            generate_ticks,
            node_samples,
            ..
        } = &slider.kind
        else {
            panic!("expected slider");
        };

        assert!((velocity - expected_velocity).abs() < 1e-12);
        assert_eq!(*slider_velocity_multiplier, 1.0);
        assert!(*generate_ticks);
        assert_eq!(node_samples.len(), 2);
        assert_eq!(node_samples[0][0].volume, 100);
        assert_eq!(slider.samples[0].volume, 100);
    }

    #[test]
    fn breaks_and_objects_are_post_processed_after_sorting() {
        let input = r#"osu file format v14

[General]
Mode: 0

[Events]
2,500,800

[HitObjects]
256,192,100,1,0
256,192,1000,1,0
256,192,2000,1,0
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        assert_eq!(beatmap.hit_objects.len(), 3);
        assert!(beatmap.hit_objects[1].new_combo);
        assert!(!beatmap.hit_objects[2].new_combo);
    }

    #[test]
    fn hit_objects_are_stable_sorted_by_start_time() {
        let input = r#"osu file format v14

[General]
Mode: 0

[HitObjects]
256,192,2000,1,0
256,192,1000,1,0
256,192,3000,1,0
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );
        let starts: Vec<f64> = beatmap
            .hit_objects
            .iter()
            .map(|object| object.start_time)
            .collect();
        assert_eq!(starts, vec![1000.0, 2000.0, 3000.0]);
    }

    #[test]
    fn slider_and_spinner_defaults_match_the_csharp_decoder() {
        let input = r#"osu file format v14

[General]
Mode: 0

[Metadata]
Title:Slider Check
Artist:OZtapM
Creator:Port
Version:Test

[Difficulty]
HPDrainRate:5
CircleSize:4
OverallDifficulty:5
SliderMultiplier:1.4
SliderTickRate:1

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
256,192,1000,1,0,0:0:0:0:
256,192,1500,2,0,L|400:192,1,100,0|0,0:0|0:0,0:0
256,192,2500,2,0,B|400:100|400:250,2,150,0|0|0,0:0|0:0|0:0,0:0
256,192,3500,2,0,P|300:100|400:192,1,120,0|0,0:0|0:0,0:0
256,192,4500,2,0,C|300:100|400:192,1,120,0|0,0:0|0:0,0:0
256,192,5500,8,0,6500,0:0:0:0:
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(
            decoder.errors().is_empty(),
            "errors: {:?}",
            decoder.errors()
        );

        let expected_durations = [
            0.0,
            357.1428571428571,
            1071.4285714285713,
            428.57142857142856,
            428.57142857142856,
            1000.0,
        ];
        assert_eq!(beatmap.hit_objects.len(), expected_durations.len());

        for (object, expected_duration) in beatmap.hit_objects.iter().zip(expected_durations) {
            assert!(
                (object.duration - expected_duration).abs() < 1e-9,
                "duration {} != {}",
                object.duration,
                expected_duration
            );
            assert_eq!(object.samples[0].bank, "normal");
            assert_eq!(object.samples[0].volume, 100);
            assert!(object.samples[0].bank_specified);
        }

        let crate::hit_objects::ConvertHitObjectKind::Slider {
            node_samples,
            repeat_count,
            ..
        } = &beatmap.hit_objects[2].kind
        else {
            panic!("expected second slider");
        };

        assert_eq!(*repeat_count, 1);
        assert_eq!(node_samples.len(), 3);
        assert!(node_samples.iter().all(|samples| samples[0].volume == 100));
    }

    #[test]
    fn invalid_timing_line_is_skipped() {
        let input = r#"osu file format v14

[General]
Mode: 0

[TimingPoints]
1000,NaN,4,1,0,100,1
"#;

        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);

        assert!(!decoder.errors().is_empty());
        assert!(beatmap.control_point_info.timing_points().is_empty());
    }
}
