//! Faithful Rust port of the OZtapM gameplay engine.
//!
//! The C# OZtapM source is the reference. This crate is being built from the
//! actual ruleset/scoring implementation rather than from another Rust player.
//! It intentionally contains no rendering or client-layer shortcuts.

pub mod beatmap;
pub mod control_points;
pub mod difficulty;
pub mod geometry;
pub mod hit_object_defaults;
pub mod hit_objects;
pub mod hit_result;
pub mod hit_samples;
pub mod hit_windows;
pub mod legacy_beatmap_decoder;
pub mod legacy_hit_object_parser;
pub mod mania_auto_generator;
pub mod mania_beatmap;
pub mod mania_beatmap_converter;
pub mod mania_health;
pub mod mania_objects;
pub mod mania_play;
pub mod mania_replay;
pub mod mania_score;
pub mod mania_star;
pub mod mania_scroll;
pub mod mods;
pub mod path_approximator;
pub mod ruleset_hit_windows;
pub mod slider_path;
