//! Decode a `.osu` file with the Rust port and print a short summary.
//!
//! Usage: cargo run --release --example decode_beatmap -- path/to/file.osu

use std::env;
use std::fs;

use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: decode_beatmap <file.osu>");
        std::process::exit(2);
    };

    let text = fs::read_to_string(&path).expect("read .osu file");
    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    println!(
        "title: {} - {}",
        beatmap.metadata.artist, beatmap.metadata.title
    );
    println!("version: {}", beatmap.metadata.version);
    println!(
        "ruleset: {:?} (mode {})",
        beatmap.ruleset,
        beatmap.ruleset.online_id()
    );
    println!("format: v{}", beatmap.format_version);
    println!(
        "difficulty: hp={} cs={} od={} ar={} sv={} tick={}",
        beatmap.difficulty.drain_rate,
        beatmap.difficulty.circle_size,
        beatmap.difficulty.overall_difficulty,
        beatmap.difficulty.approach_rate,
        beatmap.difficulty.slider_multiplier,
        beatmap.difficulty.slider_tick_rate
    );
    println!(
        "timing points: {}, difficulty points: {}, effect points: {}, sample points: {}",
        beatmap.control_point_info.timing_points().len(),
        beatmap.control_point_info.difficulty_points().len(),
        beatmap.control_point_info.effect_points().len(),
        beatmap.control_point_info.sample_points().len()
    );
    println!("breaks: {}", beatmap.breaks.len());
    println!("raw hit object lines: {}", beatmap.hit_object_lines.len());
    println!("parsed hit objects: {}", beatmap.hit_objects.len());

    if !decoder.errors().is_empty() {
        println!("errors ({}):", decoder.errors().len());
        for error in decoder.errors().iter().take(20) {
            println!("  {error}");
        }
        std::process::exit(1);
    }
}
