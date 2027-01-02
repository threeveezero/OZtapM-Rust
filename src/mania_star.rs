//! Port of osu!lazer's mania star rating (`ManiaDifficultyCalculator`, the
//! `Strain` skill and its two evaluators), at normal speed.

use crate::mania_beatmap::ManiaBeatmap;
use crate::mania_objects::ManiaObject;

const DIFFICULTY_MULTIPLIER: f64 = 0.018;
const INDIVIDUAL_DECAY: f64 = 0.125;
const OVERALL_DECAY: f64 = 0.30;
const SECTION: f64 = 400.0;
const PEAK_WEIGHT: f64 = 0.9;
const RELEASE_THRESHOLD: f64 = 30.0;

fn decay(value: f64, delta: f64, base: f64) -> f64 {
    value * base.powf(delta / 1000.0)
}

fn bigger(left: f64, right: f64) -> bool {
    left - right > 1.0
}

pub fn star_rating(beatmap: &ManiaBeatmap) -> f64 {
    let mut notes: Vec<(f64, f64, usize)> = beatmap
        .hit_objects
        .iter()
        .map(|object| match object {
            ManiaObject::Note(note) => (note.start_time, note.start_time, note.column),
            ManiaObject::Hold(hold) => (hold.start_time, hold.end_time(), hold.column),
        })
        .map(|(start, end, column)| (start, end, column.max(0) as usize))
        .collect();
    notes.sort_by_key(|note| note.0.round() as i64);
    if notes.len() < 2 {
        return 0.0;
    }
    let columns = notes.iter().map(|note| note.2 + 1).max().unwrap_or(1);

    // The last processed note of each column, and its individual strain.
    let mut previous: Vec<Option<(f64, f64)>> = vec![None; columns];
    let mut individual = vec![0.0; columns];
    let mut highest = 0.0_f64;
    let mut overall = 1.0_f64;
    let mut strain = 0.0_f64;
    let mut peak = 0.0_f64;
    let mut peaks = Vec::new();
    let mut section_end = (notes[1].0 / SECTION).ceil() * SECTION;

    for index in 1..notes.len() {
        let (start, end, column) = notes[index];
        let last_start = notes[index - 1].0;
        while start > section_end {
            peaks.push(peak);
            // The first processed note has no predecessor to decay from.
            peak = if index > 1 {
                decay(highest, section_end - last_start, INDIVIDUAL_DECAY)
                    + decay(overall, section_end - last_start, OVERALL_DECAY)
            } else {
                0.0
            };
            section_end += SECTION;
        }

        let delta = start - last_start;
        let column_delta = previous[column].map_or(start, |(before, _)| start - before);

        let mut hold_factor = 1.0;
        let mut overlapping = false;
        let mut closest_end = (end - start).abs();
        for &(other_start, other_end) in previous.iter().flatten() {
            overlapping |= bigger(other_end, start)
                && bigger(end, other_end)
                && bigger(start, other_start);
            if bigger(other_end, end) && bigger(start, other_start) {
                hold_factor = 1.25;
            }
            closest_end = closest_end.min((end - other_end).abs());
        }
        let addition = if overlapping {
            1.0 / (1.0 + (0.27 * (RELEASE_THRESHOLD - closest_end)).exp())
        } else {
            0.0
        };

        individual[column] =
            decay(individual[column], column_delta, INDIVIDUAL_DECAY) + 2.0 * hold_factor;
        highest = if delta <= 1.0 {
            highest.max(individual[column])
        } else {
            individual[column]
        };
        overall = decay(overall, delta, OVERALL_DECAY) + (1.0 + addition) * hold_factor;
        strain = highest + overall;
        peak = peak.max(strain);
        previous[column] = Some((start, end));
    }
    debug_assert!(strain > 0.0);
    peaks.push(peak);

    peaks.retain(|value| *value > 0.0);
    peaks.sort_by(|left, right| right.total_cmp(left));
    let mut weight = 1.0;
    let mut total = 0.0;
    for value in peaks {
        total += value * weight;
        weight *= PEAK_WEIGHT;
    }
    total * DIFFICULTY_MULTIPLIER
}
