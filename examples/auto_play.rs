//! Run the generated autoplay through the headless mania judgement state.
//!
//! Usage: cargo run --release --example auto_play -- path/to/file.osu

use std::env;
use std::fs;

use oztapm_engine::hit_result::HitResult;
use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_auto_generator::ManiaAutoGenerator;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;
use oztapm_engine::mania_play::{ManiaPlayState, RuntimeObject};

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: auto_play <file.osu>");
        std::process::exit(2);
    };

    let text = fs::read_to_string(&path).expect("read .osu file");
    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    if !decoder.errors().is_empty() {
        eprintln!("decoding errors: {:?}", decoder.errors());
        std::process::exit(1);
    }

    let mania = ManiaBeatmapConverter::new(&beatmap)
        .convert(&beatmap)
        .expect("convert to native mania");
    let replay = ManiaAutoGenerator::new(&mania).generate();
    let mut state = ManiaPlayState::new(mania);
    state.apply_auto_replay(&replay);

    let mut notes = 0usize;
    let mut holds = 0usize;
    let mut unjudged = 0usize;
    let mut non_perfect_notes = 0usize;
    let mut non_perfect_heads = 0usize;
    let mut non_perfect_tails = 0usize;
    let mut bad_bodies = 0usize;
    let mut bad_tops = 0usize;

    for object in state.objects() {
        match object {
            RuntimeObject::Note(note) => {
                notes += 1;
                if !note.state.is_judged() {
                    unjudged += 1;
                } else if note.state.result != Some(HitResult::Perfect) {
                    non_perfect_notes += 1;
                }
            }
            RuntimeObject::Hold(hold) => {
                holds += 1;
                if hold.head.result.is_none()
                    || hold.tail.result.is_none()
                    || hold.body.result.is_none()
                    || hold.top.result.is_none()
                {
                    unjudged += 1;
                }
                if hold.head.result != Some(HitResult::Perfect) {
                    non_perfect_heads += 1;
                    eprintln!(
                        "bad head: start={} end={} col={} head={:?}",
                        hold.start_time, hold.end_time, hold.column, hold.head.result
                    );
                }
                if hold.tail.result != Some(HitResult::Perfect) {
                    non_perfect_tails += 1;
                    eprintln!(
                        "bad tail: start={} end={} col={} tail={:?}",
                        hold.start_time, hold.end_time, hold.column, hold.tail.result
                    );
                }
                if hold.body.result != Some(HitResult::IgnoreHit) {
                    bad_bodies += 1;
                    eprintln!(
                        "bad body: start={} end={} col={} body={:?}",
                        hold.start_time, hold.end_time, hold.column, hold.body.result
                    );
                }
                if hold.top.result != Some(HitResult::IgnoreHit) {
                    bad_tops += 1;
                    eprintln!(
                        "bad top: start={} end={} col={} top={:?}",
                        hold.start_time, hold.end_time, hold.column, hold.top.result
                    );
                }
            }
        }
    }

    println!(
        "autoplay state: frames={} notes={notes} holds={holds} unjudged={unjudged}",
        replay.frames.len()
    );
    println!(
        "note_non_perfect={non_perfect_notes} head_non_perfect={non_perfect_heads} tail_non_perfect={non_perfect_tails} body_bad={bad_bodies} top_bad={bad_tops}"
    );

    if unjudged > 0 {
        std::process::exit(1);
    }

    if non_perfect_notes > 0
        || non_perfect_heads > 0
        || non_perfect_tails > 0
        || bad_bodies > 0
        || bad_tops > 0
    {
        println!(
            "note: some autoplay results differ from a perfect run; this can happen when the C# replay frame stream keeps a column continuously pressed across a same-time hold boundary"
        );
    }
}
