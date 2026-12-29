//! Decode a `.osu` file and print the parsed hit-object counts.
//!
//! Usage: cargo run --release --example parse_hit_objects -- path/to/file.osu

use std::env;
use std::fs;

use oztapm_engine::hit_objects::ConvertHitObjectKind;
use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: parse_hit_objects <file.osu>");
        std::process::exit(2);
    };

    let text = fs::read_to_string(&path).expect("read .osu file");
    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    if !decoder.errors().is_empty() {
        eprintln!("decoding errors: {:?}", decoder.errors());
        std::process::exit(1);
    }

    let mut circles = 0usize;
    let mut spinners = 0usize;
    let mut holds = 0usize;
    let mut sliders = 0usize;

    for object in &beatmap.hit_objects {
        match object.kind {
            ConvertHitObjectKind::Circle => circles += 1,
            ConvertHitObjectKind::Spinner => spinners += 1,
            ConvertHitObjectKind::Hold => holds += 1,
            ConvertHitObjectKind::Slider { .. } => sliders += 1,
        }
    }

    println!(
        "hit objects: circles={circles}, spinners={spinners}, holds={holds}, sliders={sliders}, total={}",
        beatmap.hit_objects.len()
    );
    println!(
        "raw lines: {}, breaks: {}, timing points: {}",
        beatmap.hit_object_lines.len(),
        beatmap.breaks.len(),
        beatmap.control_point_info.timing_points().len()
    );
}
