//! Port of the hit-object default-application and sample pass in
//! `LegacyBeatmapDecoder.cs`, `ConvertSlider.ApplyDefaultsToSelf`, and
//! `HitObject.ApplyDefaultsToSelf`.
//!
//! The C# decoder applies these once immediately while parsing and again after
//! all timing points are known. The Rust decoder parses objects first and then
//! applies the pass once after timing-point flushing, which produces the same
//! final state while avoiding a transient, incorrect pass.

use crate::beatmap::{Beatmap, BeatmapDifficulty};
use crate::control_points::{ControlPointInfo, SampleControlPoint};
use crate::hit_objects::{ConvertHitObject, ConvertHitObjectKind};
use crate::hit_samples::{apply_sample_control_point, HitSampleInfo};

/// Port of `LegacyBeatmapDecoder.CONTROL_POINT_LENIENCY`.
pub const CONTROL_POINT_LENIENCY: f64 = 5.0;
const BASE_SCORING_DISTANCE: f64 = 100.0;
const HIT_OBJECT_CONTROL_POINT_LENIENCY: f64 = 1.0;

/// Applies defaults and sample-control-point values to one parsed object.
pub fn apply_defaults_and_samples(
    object: &mut ConvertHitObject,
    control_points: &ControlPointInfo,
    difficulty: &BeatmapDifficulty,
) {
    let difficulty_point = control_points.difficulty_point_at(object.start_time);
    object.kiai = control_points
        .effect_point_at(object.start_time + HIT_OBJECT_CONTROL_POINT_LENIENCY)
        .kiai_mode;

    if let ConvertHitObjectKind::Slider {
        path,
        repeat_count,
        velocity,
        slider_velocity_multiplier,
        generate_ticks,
        ..
    } = &mut object.kind
    {
        // `LegacyBeatmapDecoder.applyDefaults` sets these two interface
        // properties before `HitObject.ApplyDefaults`.
        *generate_ticks = difficulty_point.generate_ticks;
        *slider_velocity_multiplier = difficulty_point.slider_velocity;

        let timing_point = control_points.timing_point_at(object.start_time);
        let scoring_distance =
            BASE_SCORING_DISTANCE * difficulty.slider_multiplier * *slider_velocity_multiplier;
        *velocity = scoring_distance / timing_point.beat_length;

        let span_count = (*repeat_count + 1) as f64;
        object.duration = span_count * path.distance() / *velocity;
    }

    if matches!(object.kind, ConvertHitObjectKind::Slider { .. }) {
        // Slider samples use the start time + 6 ms; slider node samples use
        // each node's start + 5 ms.
        let main_point =
            control_points.sample_point_at(object.start_time + CONTROL_POINT_LENIENCY + 1.0);
        apply_to_samples(&mut object.samples, &main_point);

        if let ConvertHitObjectKind::Slider {
            repeat_count,
            node_samples,
            ..
        } = &mut object.kind
        {
            let span_count = (*repeat_count + 1) as f64;
            let duration = object.duration;
            let start_time = object.start_time;

            for (i, samples) in node_samples.iter_mut().enumerate() {
                let time = start_time + i as f64 * duration / span_count + CONTROL_POINT_LENIENCY;
                let point = control_points.sample_point_at(time);
                apply_to_samples(samples, &point);
            }
        }
    } else {
        let point = control_points.sample_point_at(object.end_time() + CONTROL_POINT_LENIENCY);
        apply_to_samples(&mut object.samples, &point);
    }
}

/// Port of `LegacyBeatmapDecoder.postProcessBreaks`.
pub fn post_process_breaks(beatmap: &mut Beatmap) {
    let breaks = beatmap.breaks.clone();
    let mut current_break = 0usize;
    let mut force_new_combo = false;

    for object in &mut beatmap.hit_objects {
        while current_break < breaks.len() && breaks[current_break].end < object.start_time {
            force_new_combo = true;
            current_break += 1;
        }

        object.new_combo |= force_new_combo;
        force_new_combo = false;
    }
}

fn apply_to_samples(samples: &mut [HitSampleInfo], point: &SampleControlPoint) {
    for sample in samples {
        *sample = apply_sample_control_point(sample, point);
    }
}
