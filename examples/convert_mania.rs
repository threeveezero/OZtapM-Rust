//! Decode a native mania `.osu` file and convert it with the Rust port.
//!
//! Usage: cargo run --release --example convert_mania -- path/to/file.osu

use std::env;
use std::fs;

use oztapm_engine::hit_result::HitResult;
use oztapm_engine::hit_windows::HitWindows;
use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;
use oztapm_engine::mania_objects::ManiaObject;

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: convert_mania <file.osu>");
        std::process::exit(2);
    };

    let text = fs::read_to_string(&path).expect("read .osu file");
    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    if !decoder.errors().is_empty() {
        eprintln!("decoding errors: {:?}", decoder.errors());
        std::process::exit(1);
    }

    let converter = ManiaBeatmapConverter::new(&beatmap);
    let mania = match converter.convert(&beatmap) {
        Ok(mania) => mania,
        Err(error) => {
            eprintln!("conversion error: {error}");
            std::process::exit(1);
        }
    };

    let mut notes = 0usize;
    let mut holds = 0usize;
    let mut columns = vec![0usize; mania.total_columns() as usize];

    for object in &mania.hit_objects {
        columns[object.column() as usize] += 1;
        match object {
            ManiaObject::Note(_) => notes += 1,
            ManiaObject::Hold(_) => holds += 1,
        }
    }

    println!(
        "mania conversion: target_columns={} total_columns={} dual={} stages={}",
        converter.target_columns,
        converter.total_columns,
        converter.dual,
        mania.stages.len()
    );
    println!(
        "objects: notes={notes} holds={holds} total={}",
        mania.hit_objects.len()
    );

    for (column, count) in columns.iter().enumerate() {
        println!("column {column}: {count}");
    }

    if let Some(object) = mania.hit_objects.first() {
        match object {
            ManiaObject::Note(note) => {
                println!(
                    "first note: start={} column={} miss_window={}",
                    note.start_time,
                    note.column,
                    note.hit_windows.window_for(HitResult::Miss)
                );
            }
            ManiaObject::Hold(hold) => {
                println!(
                    "first hold: start={} end={} column={} head_miss_window={} tail_max_offset={}",
                    hold.start_time,
                    hold.end_time(),
                    hold.column,
                    hold.head.hit_windows.window_for(HitResult::Miss),
                    hold.maximum_judgement_offset()
                );
            }
        }
    }
}
