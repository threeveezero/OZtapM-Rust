//! Decode/convert a native mania `.osu` file and print mania autoplay frames.
//!
//! Usage: cargo run --release --example auto_mania -- path/to/file.osu

use std::env;
use std::fs;

use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_auto_generator::ManiaAutoGenerator;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: auto_mania <file.osu>");
        std::process::exit(2);
    };

    let text = fs::read_to_string(&path).expect("read .osu file");
    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    if !decoder.errors().is_empty() {
        eprintln!("decoding errors: {:?}", decoder.errors());
        std::process::exit(1);
    }

    let mania = match ManiaBeatmapConverter::new(&beatmap).convert(&beatmap) {
        Ok(mania) => mania,
        Err(error) => {
            eprintln!("conversion error: {error}");
            std::process::exit(1);
        }
    };

    let replay = ManiaAutoGenerator::new(&mania).generate();
    println!("auto frames: {}", replay.frames.len());

    for frame in replay.frames.iter().take(16) {
        println!("frame time={} actions={:?}", frame.time, frame.actions);
    }
}
