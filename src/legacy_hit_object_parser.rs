//! Port of `osu.Game/Rulesets/Objects/Legacy/ConvertHitObjectParser.cs`.
//!
//! Circles, spinners, BMS/mania holds, and sliders are now all parsed. Slider
//! control-point conversion follows the C# parser exactly, including the
//! legacy implicit-segment and perfect-curve edge cases.

use crate::geometry::{Precision, Vec2};
use crate::hit_objects::{ConvertHitObject, ConvertHitObjectKind, LegacyHitObjectType};
use crate::hit_samples::{
    convert_sound_type, read_custom_sample_banks, LegacyHitSoundType, SampleBankInfo,
};
use crate::slider_path::{PathControlPoint, PathType, SliderPath};

pub const MAX_COORDINATE_VALUE: f32 = 131072.0;
pub const MAX_PARSE_VALUE: f64 = i32::MAX as f64;
pub const FIRST_LAZER_VERSION: i32 = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitObjectParseError {
    pub message: String,
}

impl HitObjectParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for HitObjectParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HitObjectParseError {}

/// Stateful converter matching the relevant fields of
/// `ConvertHitObjectParser`.
pub struct LegacyHitObjectParser {
    offset: f64,
    format_version: i32,
    first_object: bool,
    last_was_spinner: bool,
}

impl LegacyHitObjectParser {
    pub fn new(offset: f64, format_version: i32) -> Self {
        Self {
            offset,
            format_version,
            first_object: true,
            last_was_spinner: false,
        }
    }

    pub fn offset(&self) -> f64 {
        self.offset
    }

    pub fn format_version(&self) -> i32 {
        self.format_version
    }

    pub fn parse_line(&mut self, text: &str) -> Result<ConvertHitObject, HitObjectParseError> {
        let split: Vec<&str> = text.split(',').collect();

        if split.len() < 5 {
            return Err(HitObjectParseError::new("hit object has too few fields"));
        }

        let mut x = parse_f32_limited(split[0], MAX_COORDINATE_VALUE)
            .map_err(HitObjectParseError::new)?
            .clamp(0.0, 512.0);
        let mut y = parse_f32_limited(split[1], MAX_COORDINATE_VALUE)
            .map_err(HitObjectParseError::new)?
            .clamp(0.0, 512.0);

        if self.format_version < FIRST_LAZER_VERSION {
            x = (x as i32) as f32;
            y = (y as i32) as f32;
        }

        let raw_start_time =
            parse_f64_limit(split[2], MAX_PARSE_VALUE).map_err(HitObjectParseError::new)?;
        let start_time = raw_start_time + self.offset;

        let raw_type = parse_i32(split[3]).map_err(HitObjectParseError::new)?;
        let raw_type = LegacyHitObjectType::from_bits(raw_type);

        let combo_offset = raw_type.combo_offset_bits() >> 4;
        let explicit_new_combo = raw_type.contains(LegacyHitObjectType::NEW_COMBO);
        let object_type = raw_type
            .without(LegacyHitObjectType::COMBO_OFFSET)
            .without(LegacyHitObjectType::NEW_COMBO);

        let sound_type = parse_i32(split[4]).map_err(HitObjectParseError::new)?;
        let sound_type = LegacyHitSoundType(sound_type as u8);

        let mut bank_info = SampleBankInfo::default();
        let position = (x, y);
        let position_vec = Vec2::new(x, y);

        let (kind, new_combo, combo_offset, duration, is_spinner) = if object_type
            .contains(LegacyHitObjectType::CIRCLE)
        {
            if split.len() > 5 {
                read_custom_sample_banks(split[5], &mut bank_info, false)
                    .map_err(HitObjectParseError::new)?;
            }

            (
                ConvertHitObjectKind::Circle,
                self.first_object || self.last_was_spinner || explicit_new_combo,
                if explicit_new_combo { combo_offset } else { 0 },
                0.0,
                false,
            )
        } else if object_type.contains(LegacyHitObjectType::SLIDER) {
            let repeat_field = split
                .get(6)
                .ok_or_else(|| HitObjectParseError::new("slider has no repeat count"))?;
            let raw_repeat_count = parse_i32(repeat_field).map_err(HitObjectParseError::new)?;

            if raw_repeat_count > 9000 {
                return Err(HitObjectParseError::new("repeat count is way too high"));
            }

            // osu-stable treated the first span as a repeat, but no repeats
            // are happening yet.
            let mut repeat_count = (raw_repeat_count - 1).max(0);

            let mut length = None;

            if split.len() > 7 {
                let raw_length = parse_f64_limit(split[7], MAX_COORDINATE_VALUE as f64)
                    .map_err(HitObjectParseError::new)?;
                let raw_length = raw_length.max(0.0);

                if raw_length != 0.0 {
                    length = Some(raw_length);
                }
            }

            if split.len() > 10 {
                read_custom_sample_banks(split[10], &mut bank_info, true)
                    .map_err(HitObjectParseError::new)?;
            }

            let node_count = (repeat_count + 2) as usize;
            let mut node_bank_infos = vec![bank_info.clone(); node_count];

            if split.len() > 9 && !split[9].is_empty() {
                let sets: Vec<&str> = split[9].split('|').collect();

                for i in 0..node_count.min(sets.len()) {
                    read_custom_sample_banks(sets[i], &mut node_bank_infos[i], false)
                        .map_err(HitObjectParseError::new)?;
                }
            }

            let mut node_sound_types = vec![sound_type; node_count];

            if split.len() > 8 && !split[8].is_empty() {
                let additions: Vec<&str> = split[8].split('|').collect();

                for i in 0..node_count.min(additions.len()) {
                    let sound = parse_i32(additions[i]).unwrap_or(0);
                    node_sound_types[i] = LegacyHitSoundType(sound as u8);
                }
            }

            let mut node_samples = Vec::with_capacity(node_count);

            for i in 0..node_count {
                node_samples.push(convert_sound_type(node_sound_types[i], &node_bank_infos[i]));
            }

            let path_string = split
                .get(5)
                .ok_or_else(|| HitObjectParseError::new("slider has no path"))?;
            let control_points =
                convert_path_string(path_string, position_vec, self.format_version)
                    .map_err(HitObjectParseError::new)?;
            let path = SliderPath::new(control_points, length);

            // Known zero-length sliders with repeats are normalised in the
            // C# parser to avoid generating ungraspable nested objects.
            if Precision::almost_equals_f64(path.distance(), 0.0) {
                repeat_count = 0;

                if let (Some(first), Some(last)) =
                    (node_samples.first().cloned(), node_samples.last().cloned())
                {
                    node_samples = vec![first, last];
                }
            }

            (
                ConvertHitObjectKind::Slider {
                    path,
                    repeat_count,
                    node_samples,
                    velocity: 1.0,
                    slider_velocity_multiplier: 1.0,
                    generate_ticks: true,
                },
                self.first_object || self.last_was_spinner || explicit_new_combo,
                if explicit_new_combo { combo_offset } else { 0 },
                0.0,
                false,
            )
        } else if object_type.contains(LegacyHitObjectType::SPINNER) {
            let end_time = split
                .get(5)
                .ok_or_else(|| HitObjectParseError::new("spinner has no end time"))?;
            let raw_end_time =
                parse_f64_limit(end_time, MAX_PARSE_VALUE).map_err(HitObjectParseError::new)?;
            let duration = (raw_end_time + self.offset - start_time).max(0.0);

            if split.len() > 6 {
                read_custom_sample_banks(split[6], &mut bank_info, false)
                    .map_err(HitObjectParseError::new)?;
            }

            (
                ConvertHitObjectKind::Spinner,
                explicit_new_combo,
                0,
                duration,
                true,
            )
        } else if object_type.contains(LegacyHitObjectType::HOLD) {
            let mut end_time = start_time
                .max(parse_f64_limit(split[2], MAX_PARSE_VALUE).map_err(HitObjectParseError::new)?);

            if split.len() > 5 && !split[5].is_empty() {
                let mut end_and_banks = split[5].split(':');
                let raw_end_time = end_and_banks
                    .next()
                    .ok_or_else(|| HitObjectParseError::new("hold has no end time"))?;

                end_time = start_time.max(
                    parse_f64_limit(raw_end_time, MAX_PARSE_VALUE)
                        .map_err(HitObjectParseError::new)?,
                );

                let bank_string = end_and_banks.collect::<Vec<_>>().join(":");
                read_custom_sample_banks(&bank_string, &mut bank_info, false)
                    .map_err(HitObjectParseError::new)?;
            }

            (
                ConvertHitObjectKind::Hold,
                false,
                0,
                end_time + self.offset - start_time,
                false,
            )
        } else {
            return Err(HitObjectParseError::new(format!(
                "unknown hit object type: {}",
                split[3]
            )));
        };

        let samples = convert_sound_type(sound_type, &bank_info);

        let object = ConvertHitObject {
            start_time,
            duration,
            position,
            new_combo,
            combo_offset,
            legacy_type: object_type,
            kind,
            samples,
            kiai: false,
        };

        self.first_object = false;
        self.last_was_spinner = is_spinner;

        Ok(object)
    }
}

fn convert_path_string(
    point_string: &str,
    start_pos: Vec2,
    format_version: i32,
) -> Result<Vec<PathControlPoint>, String> {
    let point_string_split: Vec<&str> = point_string.split('|').collect();
    let mut points = Vec::new();
    let mut segments: Vec<(PathType, usize)> = Vec::new();

    for value in point_string_split {
        if value.is_empty() {
            return Err("slider path contains an empty point".to_owned());
        }

        if value.chars().next().is_some_and(char::is_alphabetic) {
            let path_type = convert_path_type(value)?;
            segments.push((path_type, points.len()));

            // The first segment is prepended by an extra zero point.
            if points.is_empty() {
                points.push(Vec2::ZERO);
            }
        } else {
            points.push(read_point(value, start_pos, format_version)?);
        }
    }

    let mut control_points = Vec::new();

    for i in 0..segments.len() {
        let (path_type, start_index) = segments[i];

        if i < segments.len() - 1 {
            let end_index = segments[i + 1].1;
            let end_point = points.get(end_index).copied();

            control_points.extend(convert_points(
                path_type,
                &points[start_index..end_index],
                end_point,
                format_version,
            ));
        } else {
            control_points.extend(convert_points(
                path_type,
                &points[start_index..],
                None,
                format_version,
            ));
        }
    }

    Ok(control_points)
}

fn convert_path_type(input: &str) -> Result<PathType, String> {
    let Some(first) = input.chars().next() else {
        return Err("slider path type is empty".to_owned());
    };

    Ok(match first {
        'B' => {
            if input.len() > 1 {
                if let Ok(degree) = input[1..].parse::<i32>() {
                    if let Some(path_type) = PathType::bspline(degree) {
                        return Ok(path_type);
                    }
                }
            }

            PathType::BEZIER
        }
        'L' => PathType::LINEAR,
        'P' => PathType::PERFECT_CURVE,
        _ => PathType::CATMULL,
    })
}

fn read_point(value: &str, start_pos: Vec2, format_version: i32) -> Result<Vec2, String> {
    let mut split = value.split(':');
    let x = split
        .next()
        .ok_or_else(|| "slider point has no x coordinate".to_owned())?;
    let y = split
        .next()
        .ok_or_else(|| "slider point has no y coordinate".to_owned())?;

    let mut x = parse_f32_limited(x, MAX_COORDINATE_VALUE)?;
    let mut y = parse_f32_limited(y, MAX_COORDINATE_VALUE)?;

    if format_version < FIRST_LAZER_VERSION {
        x = (x as i32) as f32;
        y = (y as i32) as f32;
    }

    Ok(Vec2::new(x, y) - start_pos)
}

fn convert_points(
    path_type: PathType,
    points: &[Vec2],
    end_point: Option<Vec2>,
    format_version: i32,
) -> Vec<PathControlPoint> {
    if points.is_empty() {
        return Vec::new();
    }

    let mut vertices: Vec<PathControlPoint> = points
        .iter()
        .map(|position| PathControlPoint::new(*position, None))
        .collect();

    let end_point_length = usize::from(end_point.is_some());
    let mut path_type = path_type;

    // Edge-case rules matching osu-stable.
    if path_type == PathType::PERFECT_CURVE {
        if format_version < FIRST_LAZER_VERSION {
            if vertices.len() + end_point_length != 3 {
                path_type = PathType::BEZIER;
            } else {
                let third = match end_point {
                    Some(value) => value,
                    None => points[2],
                };

                if is_linear(points[0], points[1], third) {
                    path_type = PathType::LINEAR;
                }
            }
        } else if vertices.len() + end_point_length > 3 {
            path_type = PathType::BEZIER;
        }
    }

    // The first control point must have a definite type.
    vertices[0].path_type = Some(path_type);

    let mut segments = Vec::new();
    let mut start_index = 0usize;
    let mut end_index = 0usize;

    while {
        end_index += 1;
        end_index < vertices.len()
    } {
        // Keep incrementing while an implicit segment doesn't need to be
        // started.
        if vertices[end_index].position != vertices[end_index - 1].position {
            continue;
        }

        // Legacy CATMULL sliders don't support multiple segments, so adjacent
        // CATMULL segments are treated as a single one.
        if path_type == PathType::CATMULL && end_index > 1 && format_version < FIRST_LAZER_VERSION {
            continue;
        }

        // The last control point of each segment is not allowed to start a new
        // implicit segment.
        if end_index == vertices.len() - 1 {
            continue;
        }

        vertices[end_index - 1].path_type = Some(path_type);
        segments.push(vertices[start_index..end_index].to_vec());
        start_index = end_index + 1;
    }

    if start_index < end_index {
        segments.push(vertices[start_index..end_index].to_vec());
    }

    segments.into_iter().flatten().collect()
}

fn is_linear(p0: Vec2, p1: Vec2, p2: Vec2) -> bool {
    Precision::almost_equals_f32(
        0.0,
        (p1.y - p0.y) * (p2.x - p0.x) - (p1.x - p0.x) * (p2.y - p0.y),
    )
}

fn parse_i32(value: &str) -> Result<i32, String> {
    value
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid integer {value:?}"))
}

fn parse_f32_limited(value: &str, limit: f32) -> Result<f32, String> {
    let parsed = value
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid float {value:?}"))?;

    if parsed < -limit {
        return Err(format!("value is too low: {value:?}"));
    }

    if parsed > limit {
        return Err(format!("value is too high: {value:?}"));
    }

    if parsed.is_nan() {
        return Err(format!("not a number: {value:?}"));
    }

    Ok(parsed)
}

fn parse_f64_limit(value: &str, limit: f64) -> Result<f64, String> {
    let parsed = value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid double {value:?}"))?;

    if parsed < -limit {
        return Err(format!("value is too low: {value:?}"));
    }

    if parsed > limit {
        return Err(format!("value is too high: {value:?}"));
    }

    if parsed.is_nan() {
        return Err(format!("not a number: {value:?}"));
    }

    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hit_samples::HitSampleInfo;

    #[test]
    fn circle_parses_position_time_combo_and_default_sample() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let object = parser
            .parse_line("256,192,1000,1,0,0:0:0:0:")
            .expect("circle");

        assert_eq!(object.start_time, 1000.0);
        assert_eq!(object.duration, 0.0);
        assert_eq!(object.position, (256.0, 192.0));
        assert_eq!(object.kind, ConvertHitObjectKind::Circle);
        assert_eq!(object.legacy_type, LegacyHitObjectType::CIRCLE);
        assert!(object.new_combo, "first object always starts a new combo");
        assert_eq!(object.combo_offset, 0);
        assert_eq!(object.samples.len(), 1);
        assert_eq!(object.samples[0].name, HitSampleInfo::HIT_NORMAL);
        assert_eq!(object.samples[0].bank, "normal");
    }

    #[test]
    fn combo_offset_and_new_combo_flags_match_the_csharp_parser() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let first = parser.parse_line("10,20,1000,1,0").unwrap();
        assert!(first.new_combo);

        // type 1 (circle) | 4 (new combo) | (2 << 4) (combo offset)
        let second = parser.parse_line("10,20,2000,37,0").unwrap();
        assert!(second.new_combo);
        assert_eq!(second.combo_offset, 2);
        assert_eq!(second.legacy_type, LegacyHitObjectType::CIRCLE);
    }

    #[test]
    fn spinner_duration_is_clamped_and_spinner_forces_next_combo() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let spinner = parser.parse_line("256,192,2000,8,0,3000,0:0:0:0:").unwrap();

        assert_eq!(spinner.kind, ConvertHitObjectKind::Spinner);
        assert_eq!(spinner.duration, 1000.0);
        assert_eq!(spinner.position, (256.0, 192.0));
        assert!(!spinner.new_combo);
        assert_eq!(spinner.end_time(), 3000.0);

        let next = parser.parse_line("10,20,4000,1,0").unwrap();
        assert!(
            next.new_combo,
            "the first object after a spinner starts a combo"
        );
    }

    #[test]
    fn hold_uses_the_colon_end_time_and_banks() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let hold = parser
            .parse_line("64,192,1000,128,0,2000:0:0:0:0:")
            .unwrap();

        assert_eq!(hold.kind, ConvertHitObjectKind::Hold);
        assert_eq!(hold.start_time, 1000.0);
        assert_eq!(hold.duration, 1000.0);
        assert_eq!(hold.end_time(), 2000.0);
        assert_eq!(hold.position, (64.0, 192.0));
        assert_eq!(hold.legacy_type, LegacyHitObjectType::HOLD);
    }

    #[test]
    fn old_format_truncates_coordinates_and_adds_the_offset() {
        let mut parser = LegacyHitObjectParser::new(24.0, 4);
        let object = parser.parse_line("10.9,20.9,1000,1,0").unwrap();

        assert_eq!(object.position, (10.0, 20.0));
        assert_eq!(object.start_time, 1024.0);
    }

    #[test]
    fn slider_parses_path_length_repeats_and_node_samples() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let object = parser
            .parse_line("256,192,1000,2,0,L|400:192,1,100")
            .unwrap();

        assert_eq!(object.start_time, 1000.0);
        assert_eq!(object.legacy_type, LegacyHitObjectType::SLIDER);

        let ConvertHitObjectKind::Slider {
            path,
            repeat_count,
            node_samples,
            ..
        } = object.kind
        else {
            panic!("expected slider");
        };

        assert_eq!(repeat_count, 0);
        assert_eq!(node_samples.len(), 2);
        assert!((path.distance() - 100.0).abs() < 1e-5);
    }

    #[test]
    fn perfect_curve_with_three_collinear_points_becomes_linear() {
        let mut parser = LegacyHitObjectParser::new(0.0, 14);
        let object = parser
            .parse_line("256,192,1000,2,0,P|256:192|356:192,1,150")
            .unwrap();

        let ConvertHitObjectKind::Slider { path, .. } = object.kind else {
            panic!("expected slider");
        };

        assert!((path.distance() - 150.0).abs() < 1e-5);
    }
}
