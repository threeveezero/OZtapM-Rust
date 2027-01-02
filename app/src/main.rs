mod audio;
mod content_import;
mod content_safety;
mod library_source;
mod menu_back;
mod menu_music;
mod input_test;
mod library;
mod pacing;
mod profiles;
mod renderer;
mod results;
mod scene;
mod screensaver;
mod skin;
mod skin_store;
mod storage;
mod ui;
mod song_select;
mod updater;
mod vault;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use profiles::Profiles;
use audio::{AudioPlayer, Sound, SoundEffects};
use screensaver::Screensaver;
use oztapm_engine::hit_result::HitResult;
use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_auto_generator::ManiaAutoGenerator;
use oztapm_engine::mania_beatmap::ManiaBeatmap;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;
use oztapm_engine::mania_health::ManiaHealthState;
use oztapm_engine::mania_play::{ManiaPlayState, ManiaResultPart};
use oztapm_engine::mania_replay::ManiaReplay;
use oztapm_engine::mania_score::{ManiaScoreState, ScoreRank};
use oztapm_engine::mania_scroll::{DEFAULT_SCROLL_SPEED, MAX_SCROLL_SPEED, MIN_SCROLL_SPEED};
use oztapm_engine::mods::{GameplayMods, MAX_RATE, MIN_RATE};
use library::Library;
use pacing::{
    effective_fps_cap, pace_frame, PacingMode, DEFAULT_FPS_CAP, DEFAULT_MENU_FPS_CAP, FPS_CAPS,
    MENU_FPS_CAPS,
};
use renderer::Renderer;
use results::ResultsData;
use scene::{JudgementVisual, SceneInput};
use skin::{Skin, SkinAtlas};
use ui::{UiAction, UiAssets};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

/// One decision for mouse and Escape/back actions; fading screens play it once.
fn action_sound(action: UiAction) -> Sound {
    match action {
        UiAction::BackToMenu | UiAction::SettingsBack | UiAction::LibraryBack
        | UiAction::KeyBindsBack | UiAction::ModeSelectBack | UiAction::ProfilesBack
        | UiAction::ResultsBack | UiAction::FailBack | UiAction::PauseMainMenu
        | UiAction::SkinImportCancel | UiAction::PauseResume => Sound::Back,
        UiAction::ResolutionPrev | UiAction::ResolutionNext | UiAction::FrameRatePrev
        | UiAction::FrameRateNext | UiAction::MenuFrameRatePrev | UiAction::MenuFrameRateNext => Sound::Switch,
        _ => Sound::Select,
    }
}

const DEFAULT_RESOLUTION: (u32, u32) = (1280, 720);
#[derive(Clone)]
struct Replay {
    owner: usize,
    record: profiles::Record,
    inputs: Vec<profiles::Input>,
}

struct Watching {
    replay: Replay,
    next: usize,
    /// The player's own settings, restored afterwards.
    rate: f64,
    mode: PlayMode,
}

/// Seconds for each half of the fade between screens.
const FADE: f32 = 0.4;

const RATE_PRESETS: [f64; 6] = [0.50, 0.75, 1.00, 1.25, 1.50, 2.00];

pub(crate) const RESOLUTIONS: [(u32, u32); 5] = [
    (1280, 720),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];

const KEYS_4K: [KeyCode; 4] = [KeyCode::KeyD, KeyCode::KeyF, KeyCode::KeyJ, KeyCode::KeyK];
const KEYS_5K: [KeyCode; 5] = [
    KeyCode::KeyD,
    KeyCode::KeyF,
    KeyCode::Space,
    KeyCode::KeyJ,
    KeyCode::KeyK,
];
const KEYS_6K: [KeyCode; 6] = [
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::KeyF,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
];
const KEYS_7K: [KeyCode; 7] = [
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::KeyF,
    KeyCode::Space,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
];
const KEYS_8K: [KeyCode; 8] = [
    KeyCode::KeyA,
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::KeyF,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::Semicolon,
];

fn manual_keys(total_columns: i32) -> Option<&'static [KeyCode]> {
    match total_columns {
        4 => Some(&KEYS_4K),
        5 => Some(&KEYS_5K),
        6 => Some(&KEYS_6K),
        7 => Some(&KEYS_7K),
        8 => Some(&KEYS_8K),
        _ => None,
    }
}

fn default_skin() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(executable) = env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join("skins").join("foxy2920"));
        }
    }

    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("skins")
            .join("foxy2920"),
    );

    candidates
        .into_iter()
        .find(|directory| directory.join("skin.ini").is_file())
}

const DEMO_MAP: &str = r#"osu file format v14

[General]
AudioFilename: demo.wav
Mode: 3

[Metadata]
Title: OZtapM Demo
Artist: OZtapM
Creator: OZtapM
Version: 4K

[Difficulty]
HPDrainRate: 5
CircleSize: 4
OverallDifficulty: 6
SliderMultiplier: 1.4
SliderTickRate: 1

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
64,192,1000,1,0,0:0:0:0:
64,192,1250,1,0,0:0:0:0:
192,192,1500,1,0,0:0:0:0:
320,192,1750,1,0,0:0:0:0:
448,192,2000,1,0,0:0:0:0:
448,192,2250,1,0,0:0:0:0:
320,192,2500,1,0,0:0:0:0:
192,192,2750,1,0,0:0:0:0:
64,192,3000,128,0,3500:0:0:0:0:
64,192,3750,1,0,0:0:0:0:
192,192,4000,1,0,0:0:0:0:
320,192,4250,1,0,0:0:0:0:
448,192,4500,1,0,0:0:0:0:
448,192,4750,1,0,0:0:0:0:
320,192,5000,1,0,0:0:0:0:
192,192,5250,1,0,0:0:0:0:
64,192,5500,1,0,0:0:0:0:
448,192,5750,1,0,0:0:0:0:
64,192,6000,1,0,0:0:0:0:
192,192,6250,1,0,0:0:0:0:
320,192,6500,1,0,0:0:0:0:
448,192,6750,1,0,0:0:0:0:
64,192,7000,128,0,7600:0:0:0:0:
448,192,8000,128,0,8600:0:0:0:0:
"#;

struct Config {
    map: Option<PathBuf>,
    map_entry: Option<String>,
    resolution: (u32, u32),
    scroll_speed: f64,
    fullscreen: bool,
    fps_cap: u32,
    menu_fps_cap: u32,
    pacing: PacingMode,
    resolution_explicit: bool,
    scroll_speed_explicit: bool,
    fullscreen_explicit: bool,
    fps_cap_explicit: bool,
    menu_fps_cap_explicit: bool,
    pacing_explicit: bool,
    auto: bool,
    auto_explicit: bool,
    rate_explicit: bool,
    skin: Option<PathBuf>,
    skin_explicit: bool,
    mods: GameplayMods,
}

impl Config {
    fn parse() -> Result<Self> {
        let mut config = Self {
            map: None,
            map_entry: None,
            resolution: DEFAULT_RESOLUTION,
            scroll_speed: DEFAULT_SCROLL_SPEED,
            fullscreen: false,
            fps_cap: DEFAULT_FPS_CAP,
            menu_fps_cap: DEFAULT_MENU_FPS_CAP,
            pacing: PacingMode::LowLatency,
            resolution_explicit: false,
            scroll_speed_explicit: false,
            fullscreen_explicit: false,
            fps_cap_explicit: false,
            menu_fps_cap_explicit: false,
            pacing_explicit: false,
            auto: false,
            auto_explicit: false,
            rate_explicit: false,
            skin: default_skin(),
            skin_explicit: false,
            mods: GameplayMods::default(),
        };

        let mut args = env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                "--map" | "-m" => {
                    let path = args
                        .next()
                        .ok_or_else(|| anyhow!("--map requires a .osu path"))?;
                    config.map = Some(PathBuf::from(path));
                }
                "--map-entry" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--map-entry requires a difficulty fragment"))?;
                    config.map_entry = Some(value);
                }
                "--resolution" | "-r" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--resolution requires WxH"))?;
                    config.resolution = parse_resolution(&value)?;
                    config.resolution_explicit = true;
                }
                "--scroll-speed" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--scroll-speed requires a number"))?;
                    config.scroll_speed = value
                        .parse::<f64>()
                        .with_context(|| format!("invalid scroll speed {value:?}"))?
                        .clamp(MIN_SCROLL_SPEED, MAX_SCROLL_SPEED);
                    config.scroll_speed_explicit = true;
                }
                "--fps-cap" | "--fps" | "--frame-rate" | "--fps-limit" => {
                    let value = args.next().ok_or_else(|| {
                        anyhow!("--fps-cap requires a number or 'unlimited'")
                    })?;
                    config.fps_cap = parse_fps_cap_value(&value)?;
                    config.fps_cap_explicit = true;
                }
                "--menu-fps-cap" | "--menu-fps" | "--menu-frame-rate" => {
                    let value = args.next().ok_or_else(|| {
                        anyhow!("--menu-fps-cap requires a number or 'off'")
                    })?;
                    config.menu_fps_cap = parse_menu_fps_cap_value(&value)?;
                    config.menu_fps_cap_explicit = true;
                }
                "--pacing" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--pacing requires low-latency, vsync, or mailbox"))?;
                    config.pacing = PacingMode::parse(&value).ok_or_else(|| {
                        anyhow!(
                            "unknown pacing {value:?} (use low-latency, vsync, or mailbox)"
                        )
                    })?;
                    config.pacing_explicit = true;
                }
                "--vsync" => {
                    config.pacing = PacingMode::Vsync;
                    config.pacing_explicit = true;
                }
                "--mailbox" => {
                    config.pacing = PacingMode::Mailbox;
                    config.pacing_explicit = true;
                }
                "--uncapped" => {
                    config.fps_cap = 0;
                    config.fps_cap_explicit = true;
                }
                other if other.starts_with("--fps-cap=") => {
                    let value = &other["--fps-cap=".len()..];
                    config.fps_cap = parse_fps_cap_value(value)?;
                    config.fps_cap_explicit = true;
                }
                other if other.starts_with("--menu-fps-cap=") => {
                    let value = &other["--menu-fps-cap=".len()..];
                    config.menu_fps_cap = parse_menu_fps_cap_value(value)?;
                    config.menu_fps_cap_explicit = true;
                }
                other if other.starts_with("--pacing=") => {
                    let value = &other["--pacing=".len()..];
                    config.pacing = PacingMode::parse(value).ok_or_else(|| {
                        anyhow!(
                            "unknown pacing {value:?} (use low-latency, vsync, or mailbox)"
                        )
                    })?;
                    config.pacing_explicit = true;
                }
                "--skin" | "-s" => {
                    let path = args
                        .next()
                        .ok_or_else(|| anyhow!("--skin requires a skin folder path"))?;
                    config.skin = Some(PathBuf::from(path));
                    config.skin_explicit = true;
                }
                "--fullscreen" => {
                    config.fullscreen = true;
                    config.fullscreen_explicit = true;
                }
                "--windowed" => {
                    config.fullscreen = false;
                    config.fullscreen_explicit = true;
                }
                "--play" => {
                    config.auto = false;
                    config.auto_explicit = true;
                }
                "--auto" => {
                    config.auto = true;
                    config.auto_explicit = true;
                }
                "--rate" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--rate requires a number"))?;
                    let rate = value
                        .parse::<f64>()
                        .with_context(|| format!("invalid rate {value:?}"))?;
                    config.mods.rate = rate.clamp(MIN_RATE, MAX_RATE);
                    config.rate_explicit = true;
                }
                "--mods" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--mods requires a comma-separated list"))?;

                    for token in
                        value.split(|character: char| character == ',' || character.is_whitespace())
                    {
                        if token.is_empty() {
                            continue;
                        }

                        match token.to_ascii_uppercase().as_str() {
                            "NF" | "NOFAIL" => config.mods.no_fail = true,
                            "SD" | "SUDDENDEATH" => config.mods.sudden_death = true,
                            "PF" | "PERFECT" => config.mods.perfect = true,
                            "DT" | "NC" | "NIGHTCORE" => {
                                config.mods.rate = 1.5;
                                config.rate_explicit = true;
                            }
                            "HT" | "DC" | "DAYCORE" => {
                                config.mods.rate = 0.75;
                                config.rate_explicit = true;
                            }
                            "AT" | "AUTO" => {
                                config.auto = true;
                                config.auto_explicit = true;
                            }
                            other => {
                                return Err(anyhow!(
                                    "unknown mod {other:?} (supported: NF, SD, PF, DT/NC, HT/DC, AT)"
                                ));
                            }
                        }
                    }
                }
                "--nf" | "--no-fail" => config.mods.no_fail = true,
                "--sd" | "--sudden-death" => config.mods.sudden_death = true,
                "--pf" | "--perfect" => config.mods.perfect = true,
                "--dt" | "--double-time" => {
                    config.mods.rate = 1.5;
                    config.rate_explicit = true;
                }
                "--ht" | "--half-time" => {
                    config.mods.rate = 0.75;
                    config.rate_explicit = true;
                }
                other if config.map.is_none() && !other.starts_with('-') => {
                    config.map = Some(PathBuf::from(other));
                }
                other => return Err(anyhow!("unknown argument {other:?} (try --help)")),
            }
        }

        // An explicit unlimited cap always means the unlocked immediate mode;
        // VSync/Mailbox are meaningful only for a non-zero software cap.
        if config.fps_cap == 0 {
            config.pacing = PacingMode::LowLatency;
        }

        config.mods.validate().map_err(|message| anyhow!(message))?;

        Ok(config)
    }
}

fn print_help() {
    println!("OZtapM Rust");
    println!();
    println!("Usage: oztapm [--map <file.osu>] [options]");
    println!();
    println!("Options:");
    println!("  -m, --map <file>        native mania .osu or .osz file (otherwise the bundled library opens)");
    println!("      --map-entry TEXT    for a multi-difficulty .osz, pick the .osu containing TEXT");
    println!("  -r, --resolution WxH    initial window resolution (default 1280x720)");
    println!("      --scroll-speed N    mania scroll speed, 1..40 (default 29)");
    println!(
        "      --skin PATH         load a legacy mania skin folder (default: bundled foxy2920)"
    );
    println!("      --fullscreen        start fullscreen");
    println!("      --windowed          start windowed (saved default is used otherwise)");
    println!("      --fps-cap N         gameplay cap in FPS; default 240, 0 or 'unlimited' = uncapped");
    println!("      --fps-cap=unlimited same as --fps-cap 0; forces Immediate (uncapped)");
    println!("      --menu-fps-cap N    idle/menu cap; default 60, 0 or 'off' disables it");
    println!("      --pacing MODE       low-latency, vsync, or mailbox (default low-latency)");
    println!("      --vsync | --mailbox shortcuts for --pacing");
    println!("      --uncapped          shortcut for --fps-cap=unlimited");
    println!("      --fps N             alias for --fps-cap N (0 = unlimited)");
    println!("      --play              start in manual play mode (default)");
    println!("      --auto              start in autoplay mode");
    println!("      --mods LIST         gameplay mods: NF, SD, PF, DT/NC, HT/DC, AT");
    println!("      --rate N            gameplay rate 0.50..2.00 (DT=1.5, HT=0.75)");
    println!("      --nf --sd --pf      shortcuts for No Fail / Sudden Death / Perfect");
    println!("      --dt --ht           shortcuts for 1.5x / 0.75x rate");
    println!("  -h, --help              show this help");
    println!();
    println!("Controls:");
    println!("  S       settings from the main menu");
    println!("  M       mode / speed selector from the main menu or song select");
    println!("  Esc     pause/resume in gameplay, back in menus, quit from the main menu");
    println!("  F1      cycle resolution");
    println!("  F11     toggle fullscreen");
    println!("  [ / ]   decrease / increase scroll speed");
    println!("  , / .   decrease / increase gameplay rate");
    println!("  Tab     restart and toggle Auto / Play");
    println!("  D F J K 4K play keys (5K-8K use the standard key layouts)");
    println!();
    println!("Drag and drop .osz/.osu maps or .osk skins onto the window to import them.");
}

fn parse_resolution(value: &str) -> Result<(u32, u32)> {
    let separator = value
        .find(|character: char| character == 'x' || character == 'X')
        .ok_or_else(|| anyhow!("resolution must be WxH, e.g. 1280x720"))?;
    let (width, height) = value.split_at(separator);
    let height = &height[1..];

    let width = width
        .parse::<u32>()
        .with_context(|| format!("invalid resolution width {width:?}"))?;
    let height = height
        .parse::<u32>()
        .with_context(|| format!("invalid resolution height {height:?}"))?;

    if width == 0 || height == 0 {
        return Err(anyhow!("resolution dimensions must be positive"));
    }

    Ok((width, height))
}

fn parse_fps_cap_value(value: &str) -> Result<u32> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("unlimited")
        || value.eq_ignore_ascii_case("off")
        || value.eq_ignore_ascii_case("none")
    {
        return Ok(0);
    }
    Ok(value
        .parse::<u32>()
        .with_context(|| format!("invalid frame rate cap {value:?} (0 or 'unlimited' = uncapped)"))?
        .min(1000))
}

fn parse_menu_fps_cap_value(value: &str) -> Result<u32> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("off")
        || value.eq_ignore_ascii_case("disabled")
        || value.eq_ignore_ascii_case("unlimited")
    {
        return Ok(0);
    }
    Ok(value
        .parse::<u32>()
        .with_context(|| format!("invalid menu frame rate cap {value:?} (0 or 'off' disables it)"))?
        .min(1000))
}

struct LoadedGame {
    map_id: Option<String>,
    beatmap: ManiaBeatmap,
    replay: ManiaReplay,
    song_start: f64,
    intro_delay: f64,
    label: String,
    audio_path: Option<PathBuf>,
    background_path: Option<PathBuf>,
}

fn parse_map_audio_file(map_path: &Path) -> Option<PathBuf> {
    let text = content_safety::read_text(map_path).ok()?;
    let mut section = String::new();
    let mut audio_file = String::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_ascii_lowercase();
            continue;
        }
        if section == "general" {
            if let Some(value) = line.strip_prefix("AudioFilename:") {
                audio_file = value.trim().to_owned();
            }
        }
    }
    if audio_file.is_empty() {
        return None;
    }
    content_safety::audio_asset(map_path.parent()?, &audio_file)
}

fn load_game(config: &Config) -> Result<LoadedGame> {
    load_game_source(config.map.as_deref(), config.map_entry.as_deref())
}

fn load_game_source(map: Option<&Path>, map_entry: Option<&str>) -> Result<LoadedGame> {
    let (text, source, map_dir) = match map {
        Some(path) => {
            if path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("osz"))
            {
                let entry = extract_osz(path, map_entry)?;
                let text = content_safety::read_text(&entry)
                    .with_context(|| format!("read beatmap {}", entry.display()))?;
                let source = format!(
                    "{} [{}]",
                    path.display(),
                    entry
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("selected .osu")
                );
                let map_dir = entry.parent().map(Path::to_path_buf);
                (text, source, map_dir)
            } else {
                let text = content_safety::read_text(path)
                    .with_context(|| format!("read beatmap {}", path.display()))?;
                let map_dir = path.parent().map(Path::to_path_buf);
                (text, path.display().to_string(), map_dir)
            }
        }
        None => (DEMO_MAP.to_owned(), "built-in demo".to_owned(), None),
    };

    let mut decoder = LegacyBeatmapDecoder::new();
    let beatmap = decoder.decode(&text);

    if !decoder.errors().is_empty() {
        return Err(anyhow!(
            "beatmap has {} decode error(s): {}",
            decoder.errors().len(),
            decoder.errors()[0]
        ));
    }

    let mania = ManiaBeatmapConverter::new(&beatmap)
        .convert(&beatmap)
        .with_context(|| format!("convert {source} to native mania"))?;

    let replay = ManiaAutoGenerator::new(&mania).generate();
    let first_start = mania
        .hit_objects
        .first()
        .map(|object| object.start_time())
        .unwrap_or(0.0);
    let song_start = (first_start - 2000.0).max(0.0);
    // Every song gets at least four seconds between pressing play and the
    // first note/audio. Maps with no intro would otherwise start immediately.
    let intro_delay = (4000.0 - (first_start - song_start)).max(3000.0);
    let label = if mania.metadata.title == "Unknown" && mania.metadata.artist == "Unknown" {
        source
    } else {
        format!(
            "{} - {} [{}]",
            mania.metadata.artist, mania.metadata.title, mania.metadata.version
        )
    };

    let audio_path = map_dir.as_ref().and_then(|directory| {
        let audio_file = mania.metadata.audio_file.trim();
        if audio_file.is_empty() {
            return None;
        }
        content_safety::audio_asset(directory, audio_file)
    });
    if let Some(audio) = &audio_path {
        println!("audio: {}", audio.display());
    }
    let background_path = map_dir.as_ref().and_then(|directory| {
        let background_file = mania.metadata.background_file.trim();
        if background_file.is_empty() {
            return None;
        }
        content_safety::image_asset(directory, background_file)
    });

    Ok(LoadedGame {
        map_id: map.map(|_| profiles::chart_key_text(&text)),
        beatmap: mania,
        replay,
        song_start,
        intro_delay,
        label,
        audio_path,
        background_path,
    })
}

fn extract_osz(path: &Path, map_entry: Option<&str>) -> Result<PathBuf> {
    // Use the same bounded importer as drag/drop. Never delete/reuse a cache
    // directory selected from an untrusted archive's filename.
    let directory = library::import_map_file(path)?;
    let mut maps = Vec::new();
    fn collect(root: &Path, relative: &Path, maps: &mut Vec<PathBuf>) {
        if let Ok(entries) = fs::read_dir(root.join(relative)) {
            for entry in entries.flatten() {
                let child = relative.join(entry.file_name());
                if entry.path().is_dir() { collect(root, &child, maps); }
                else if child.extension().is_some_and(|s| s.eq_ignore_ascii_case("osu")) { maps.push(child); }
            }
        }
    }
    collect(&directory, Path::new(""), &mut maps);

    if maps.is_empty() {
        return Err(anyhow!("{} contains no .osu difficulty", path.display()));
    }
    maps.sort();

    let selected = if let Some(fragment) = map_entry {
        let needle = fragment.to_ascii_lowercase();
        maps.iter()
            .find(|map| map.to_string_lossy().to_ascii_lowercase().contains(&needle))
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "no .osu in {} contains {:?} (available: {})",
                    path.display(),
                    fragment,
                    maps.iter()
                        .filter_map(|map| map.file_name().and_then(|name| name.to_str()))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?
    } else {
        maps[0].clone()
    };

    let selected_path = directory.join(&selected);
    if maps.len() > 1 {
        println!(
            "osz: {} difficulties; selected {}",
            maps.len(),
            selected
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?")
        );
        if map_entry.is_none() {
            println!("     use --map-entry TEXT to choose another difficulty");
        }
    }
    Ok(selected_path)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlayMode {
    Auto,
    Play,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Screen {
    MainMenu,
    SongSelect,
    Settings,
    LibrarySettings,
    KeyBinds,
    ModeSelect,
    SkinPrompt,
    Profiles,
    Gameplay,
}

fn slow_wallpaper_transition(from: Screen, to: Screen) -> bool {
    matches!((from, to), (Screen::MainMenu, Screen::SongSelect) | (Screen::SongSelect, Screen::MainMenu))
}

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) scroll_speed: f64,
    pub(crate) upscroll: bool,
    pub(crate) resolution: (u32, u32),
    pub(crate) fps_cap: u32,
    pub(crate) menu_fps_cap: u32,
    pub(crate) pacing: PacingMode,
    pub(crate) fullscreen: bool,
    pub(crate) auto_play: bool,
    pub(crate) rate: f64,
    pub(crate) background_brightness: f64,
    pub(crate) skin: Option<PathBuf>,
    pub(crate) osu_songs: Option<PathBuf>,
    pub(crate) volume: f64,
    pub(crate) judgement: u8,
    pub(crate) effects_volume: f64,
    pub(crate) volume_up_key: KeyCode,
    pub(crate) volume_down_key: KeyCode,
    pub(crate) wallpaper: Option<PathBuf>,
    pub(crate) profile: String,
    pub(crate) keybinds_4k: [KeyCode; 4],
    pub(crate) keybinds_7k: [KeyCode; 7],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scroll_speed: DEFAULT_SCROLL_SPEED,
            upscroll: false,
            resolution: DEFAULT_RESOLUTION,
            fps_cap: DEFAULT_FPS_CAP,
            menu_fps_cap: DEFAULT_MENU_FPS_CAP,
            pacing: PacingMode::LowLatency,
            fullscreen: false,
            auto_play: false,
            rate: 1.0,
            background_brightness: 0.55,
            skin: None,
            osu_songs: None,
            volume: 0.1,
            judgement: 0,
            effects_volume: 0.3,
            volume_up_key: KeyCode::Equal,
            volume_down_key: KeyCode::Minus,
            wallpaper: None,
            profile: String::new(),
            keybinds_4k: KEYS_4K,
            keybinds_7k: KEYS_7K,
        }
    }
}

impl Settings {
    fn load() -> Self {
        let Some(path) = settings_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return Self::default();
        };
        Self::from_text(&text)
    }

    fn from_text(text: &str) -> Self {
        let mut settings = Self::default();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "upscroll" => {
                    if let Ok(parsed) = value.parse::<bool>() {
                        settings.upscroll = parsed;
                    }
                }
                "scroll_speed" => {
                    if let Ok(parsed) = value.parse::<f64>() {
                        settings.scroll_speed =
                            parsed.clamp(MIN_SCROLL_SPEED, MAX_SCROLL_SPEED);
                    }
                }
                "resolution" => {
                    if let Ok(parsed) = parse_resolution(value) {
                        settings.resolution = parsed;
                    }
                }
                "fps_cap" | "frame_limit" => {
                    if let Ok(parsed) = parse_fps_cap_value(value) {
                        settings.fps_cap = parsed;
                    }
                }
                "menu_fps_cap" => {
                    if let Ok(parsed) = parse_menu_fps_cap_value(value) {
                        settings.menu_fps_cap = parsed;
                    }
                }
                "pacing" => {
                    if let Some(parsed) = PacingMode::parse(value) {
                        settings.pacing = parsed;
                    }
                }
                "display_fullscreen" => {
                    if let Ok(parsed) = value.parse::<bool>() {
                        settings.fullscreen = parsed;
                    }
                }
                "auto_play" => {
                    if let Ok(parsed) = value.parse::<bool>() {
                        settings.auto_play = parsed;
                    }
                }
                "rate" => {
                    if let Ok(parsed) = value.parse::<f64>() {
                        settings.rate = parsed.clamp(MIN_RATE, MAX_RATE);
                    }
                }
                "background_brightness" => {
                    if let Ok(parsed) = value.parse::<f64>() {
                        settings.background_brightness = parsed.clamp(0.0, 1.0);
                    }
                }
                "volume" => {
                    if let Ok(parsed) = value.parse::<f64>() {
                        settings.volume = parsed.clamp(0.0, 1.0);
                    }
                }
                "effects_volume" => {
                    if let Ok(parsed) = value.parse::<f64>() {
                        settings.effects_volume = parsed.clamp(0.0, 1.0);
                    }
                }
                "volume_up_key" => {
                    if let Some(key) = key_code_from_name(value) {
                        settings.volume_up_key = key;
                    }
                }
                "volume_down_key" => {
                    if let Some(key) = key_code_from_name(value) {
                        settings.volume_down_key = key;
                    }
                }
                "judgement" => settings.judgement = value.parse().unwrap_or(0).min(2),
                "wallpaper" => {
                    let path = PathBuf::from(value);
                    if path.is_file() {
                        settings.wallpaper = Some(path);
                    }
                }
                "profile" => settings.profile = value.to_owned(),
                "osu_songs" => {
                    // Retain the user's explicit selection when the drive is offline.
                    if !value.is_empty() && value.len() <= 32768 && !value.chars().any(char::is_control) {
                        settings.osu_songs = Some(PathBuf::from(value));
                    }
                }
                "skin" => {
                    let path = PathBuf::from(value);
                    if path.join("skin.ini").is_file() {
                        settings.skin = Some(path);
                    }
                }
                "keys_4k" => {
                    if let Some(keys) = parse_key_list(value, 4) {
                        settings.keybinds_4k = [
                            keys[0], keys[1], keys[2], keys[3],
                        ];
                    }
                }
                "keys_7k" => {
                    if let Some(keys) = parse_key_list(value, 7) {
                        settings.keybinds_7k = [
                            keys[0], keys[1], keys[2], keys[3], keys[4], keys[5], keys[6],
                        ];
                    }
                }
                _ => {}
            }
        }
        if settings.fps_cap == 0 {
            settings.pacing = PacingMode::LowLatency;
        }
        settings
    }

    fn apply_cli(&mut self, config: &Config) {
        if config.scroll_speed_explicit {
            self.scroll_speed = config.scroll_speed;
        }
        if config.resolution_explicit {
            self.resolution = config.resolution;
        }
        if config.fullscreen_explicit {
            self.fullscreen = config.fullscreen;
        }
        if config.fps_cap_explicit {
            self.fps_cap = config.fps_cap;
        }
        if config.menu_fps_cap_explicit {
            self.menu_fps_cap = config.menu_fps_cap;
        }
        if config.pacing_explicit {
            if self.fps_cap == 0 && !config.fps_cap_explicit {
                self.fps_cap = DEFAULT_FPS_CAP;
            }
            self.pacing = config.pacing;
        }
        if config.auto_explicit {
            self.auto_play = config.auto;
        }
        if config.rate_explicit {
            self.rate = config.mods.rate;
        }
        if config.skin_explicit {
            self.skin = config.skin.clone();
        }
        if self.fps_cap == 0 {
            self.pacing = PacingMode::LowLatency;
        }
    }

    fn to_text(&self) -> String {
        let keys_4k = self
            .keybinds_4k
            .iter()
            .map(|key| key_code_label(*key))
            .collect::<Vec<_>>()
            .join(",");
        let keys_7k = self
            .keybinds_7k
            .iter()
            .map(|key| key_code_label(*key))
            .collect::<Vec<_>>()
            .join(",");
        let skin = self
            .skin
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let text = format!(
            "scroll_speed={}\nresolution={}x{}\nfps_cap={}\nmenu_fps_cap={}\npacing={}\ndisplay_fullscreen={}\nauto_play={}\nrate={}\nbackground_brightness={}\nskin={}\nkeys_4k={}\nkeys_7k={}\nvolume={}\nwallpaper={}\nprofile={}\neffects_volume={}\nvolume_up_key={}\nvolume_down_key={}\njudgement={}\n",
            self.scroll_speed,
            self.resolution.0,
            self.resolution.1,
            self.fps_cap,
            self.menu_fps_cap,
            self.pacing.config_name(),
            self.fullscreen,
            self.auto_play,
            self.rate,
            self.background_brightness,
            skin,
            keys_4k,
            keys_7k,
            self.volume,
            self.wallpaper
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            self.profile,
            self.effects_volume,
            key_code_label(self.volume_up_key),
            key_code_label(self.volume_down_key),
            self.judgement
        );
        format!("{text}upscroll={}\nosu_songs={}\n", self.upscroll,
            self.osu_songs.as_ref().map(|p| p.display().to_string()).unwrap_or_default())
    }

    fn save(&self) {
        let Some(path) = settings_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let text = self.to_text();
        if let Err(error) = fs::write(&path, text) {
            eprintln!("failed to save settings to {}: {error}", path.display());
        }
    }

    fn manual_keys(&self, total_columns: i32) -> Option<&[KeyCode]> {
        match total_columns {
            4 => Some(&self.keybinds_4k),
            5 => Some(&KEYS_5K),
            6 => Some(&KEYS_6K),
            7 => Some(&self.keybinds_7k),
            8 => Some(&KEYS_8K),
            _ => None,
        }
    }
}

/// Frame timing of the song being played.
#[derive(Default)]
struct FrameStats {
    frames: u32,
    seconds: f64,
    worst: f64,
    slow: u32,
}

impl FrameStats {
    fn add(&mut self, gap: f64) {
        self.frames += 1;
        self.seconds += gap;
        self.worst = self.worst.max(gap);
        self.slow += u32::from(gap > 0.05);
    }
}

fn fullscreen_marker() -> Option<PathBuf> {
    storage::data_root().map(|root| root.join("fullscreen.lock"))
}

fn set_fullscreen_marker(active: bool) {
    let Some(path) = fullscreen_marker() else {
        return;
    };
    if active {
        // Flushed to disk so it survives a forced power-off.
        if let Ok(file) = fs::File::create(path) {
            let _ = file.sync_all();
        }
    } else {
        let _ = fs::remove_file(path);
    }
}

const MENU_THEME_NAME: &str = "menu_theme.ogg";

/// The theme is built into the game and unpacked for the audio player.
fn menu_theme_file() -> Option<PathBuf> {
    const THEME: &[u8] = include_bytes!("../assets/sounds/menu_theme.ogg");
    let path = storage::data_root()?.join(MENU_THEME_NAME);
    let current = fs::metadata(&path).is_ok_and(|data| data.len() == THEME.len() as u64);
    if !current {
        if let Err(error) = fs::write(&path, THEME) {
            eprintln!("cannot unpack the menu theme: {error}");
            return None;
        }
    }
    Some(path)
}

fn settings_path() -> Option<PathBuf> {
    storage::settings_file()
}

fn parse_key_list(value: &str, expected: usize) -> Option<Vec<KeyCode>> {
    let keys: Vec<KeyCode> = value
        .split(',')
        .map(|part| key_code_from_name(part.trim()))
        .collect::<Option<Vec<_>>>()?;
    (keys.len() == expected).then_some(keys)
}

pub(crate) fn key_code_label(key: KeyCode) -> String {
    key_code_name(key).unwrap_or("?").to_owned()
}

fn key_code_name(key: KeyCode) -> Option<&'static str> {
    Some(match key {
        KeyCode::IntlBackslash => "INTL\\",
        KeyCode::Numpad0 => "NUM0",
        KeyCode::Numpad1 => "NUM1",
        KeyCode::Numpad2 => "NUM2",
        KeyCode::Numpad3 => "NUM3",
        KeyCode::Numpad4 => "NUM4",
        KeyCode::Numpad5 => "NUM5",
        KeyCode::Numpad6 => "NUM6",
        KeyCode::Numpad7 => "NUM7",
        KeyCode::Numpad8 => "NUM8",
        KeyCode::Numpad9 => "NUM9",
        KeyCode::NumpadAdd => "NUM+",
        KeyCode::NumpadSubtract => "NUM-",
        KeyCode::NumpadMultiply => "NUM*",
        KeyCode::NumpadDivide => "NUM/",
        KeyCode::NumpadDecimal => "NUM.",
        KeyCode::NumpadEnter => "NUMENTER",
        KeyCode::Backquote => "`",
        KeyCode::Backslash => "\\",
        KeyCode::BracketLeft => "[",
        KeyCode::BracketRight => "]",
        KeyCode::Comma => "COMMA",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        KeyCode::Equal => "=",
        KeyCode::KeyA => "A",
        KeyCode::KeyB => "B",
        KeyCode::KeyC => "C",
        KeyCode::KeyD => "D",
        KeyCode::KeyE => "E",
        KeyCode::KeyF => "F",
        KeyCode::KeyG => "G",
        KeyCode::KeyH => "H",
        KeyCode::KeyI => "I",
        KeyCode::KeyJ => "J",
        KeyCode::KeyK => "K",
        KeyCode::KeyL => "L",
        KeyCode::KeyM => "M",
        KeyCode::KeyN => "N",
        KeyCode::KeyO => "O",
        KeyCode::KeyP => "P",
        KeyCode::KeyQ => "Q",
        KeyCode::KeyR => "R",
        KeyCode::KeyS => "S",
        KeyCode::KeyT => "T",
        KeyCode::KeyU => "U",
        KeyCode::KeyV => "V",
        KeyCode::KeyW => "W",
        KeyCode::KeyX => "X",
        KeyCode::KeyY => "Y",
        KeyCode::KeyZ => "Z",
        KeyCode::Minus => "-",
        KeyCode::Period => ".",
        KeyCode::Quote => "'",
        KeyCode::Semicolon => ";",
        KeyCode::Slash => "/",
        KeyCode::Space => "SPACE",
        KeyCode::Enter => "ENTER",
        KeyCode::Tab => "TAB",
        KeyCode::Backspace => "BACKSPACE",
        KeyCode::Escape => "ESC",
        KeyCode::ArrowUp => "UP",
        KeyCode::ArrowDown => "DOWN",
        KeyCode::ArrowLeft => "LEFT",
        KeyCode::ArrowRight => "RIGHT",
        KeyCode::ShiftLeft => "LSHIFT",
        KeyCode::ShiftRight => "RSHIFT",
        KeyCode::ControlLeft => "LCTRL",
        KeyCode::ControlRight => "RCTRL",
        KeyCode::AltLeft => "LALT",
        KeyCode::AltRight => "RALT",
        KeyCode::Insert => "INSERT",
        KeyCode::Delete => "DELETE",
        KeyCode::Home => "HOME",
        KeyCode::End => "END",
        KeyCode::PageUp => "PAGEUP",
        KeyCode::PageDown => "PAGEDOWN",
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        _ => return None,
    })
}

fn key_bind_allowed(code: KeyCode) -> bool {
    key_code_name(code).is_some()
        && !matches!(
            code,
            KeyCode::Escape
                | KeyCode::F1
                | KeyCode::F11
                | KeyCode::F3
                | KeyCode::Tab
        )
}

fn key_code_from_name(name: &str) -> Option<KeyCode> {
    let upper = name.trim().to_ascii_uppercase();
    Some(match upper.as_str() {
        "INTL\\" => KeyCode::IntlBackslash,
        "NUM0" => KeyCode::Numpad0,
        "NUM1" => KeyCode::Numpad1,
        "NUM2" => KeyCode::Numpad2,
        "NUM3" => KeyCode::Numpad3,
        "NUM4" => KeyCode::Numpad4,
        "NUM5" => KeyCode::Numpad5,
        "NUM6" => KeyCode::Numpad6,
        "NUM7" => KeyCode::Numpad7,
        "NUM8" => KeyCode::Numpad8,
        "NUM9" => KeyCode::Numpad9,
        "NUM+" => KeyCode::NumpadAdd,
        "NUM-" => KeyCode::NumpadSubtract,
        "NUM*" => KeyCode::NumpadMultiply,
        "NUM/" => KeyCode::NumpadDivide,
        "NUM." => KeyCode::NumpadDecimal,
        "NUMENTER" => KeyCode::NumpadEnter,
        "`" => KeyCode::Backquote,
        "\\" => KeyCode::Backslash,
        "[" => KeyCode::BracketLeft,
        "]" => KeyCode::BracketRight,
        "," | "COMMA" => KeyCode::Comma,
        "0" => KeyCode::Digit0,
        "1" => KeyCode::Digit1,
        "2" => KeyCode::Digit2,
        "3" => KeyCode::Digit3,
        "4" => KeyCode::Digit4,
        "5" => KeyCode::Digit5,
        "6" => KeyCode::Digit6,
        "7" => KeyCode::Digit7,
        "8" => KeyCode::Digit8,
        "9" => KeyCode::Digit9,
        "=" => KeyCode::Equal,
        "A" => KeyCode::KeyA,
        "B" => KeyCode::KeyB,
        "C" => KeyCode::KeyC,
        "D" => KeyCode::KeyD,
        "E" => KeyCode::KeyE,
        "F" => KeyCode::KeyF,
        "G" => KeyCode::KeyG,
        "H" => KeyCode::KeyH,
        "I" => KeyCode::KeyI,
        "J" => KeyCode::KeyJ,
        "K" => KeyCode::KeyK,
        "L" => KeyCode::KeyL,
        "M" => KeyCode::KeyM,
        "N" => KeyCode::KeyN,
        "O" => KeyCode::KeyO,
        "P" => KeyCode::KeyP,
        "Q" => KeyCode::KeyQ,
        "R" => KeyCode::KeyR,
        "S" => KeyCode::KeyS,
        "T" => KeyCode::KeyT,
        "U" => KeyCode::KeyU,
        "V" => KeyCode::KeyV,
        "W" => KeyCode::KeyW,
        "X" => KeyCode::KeyX,
        "Y" => KeyCode::KeyY,
        "Z" => KeyCode::KeyZ,
        "-" => KeyCode::Minus,
        "." => KeyCode::Period,
        "'" => KeyCode::Quote,
        ";" => KeyCode::Semicolon,
        "/" => KeyCode::Slash,
        "SPACE" => KeyCode::Space,
        "ENTER" => KeyCode::Enter,
        "TAB" => KeyCode::Tab,
        "BACKSPACE" => KeyCode::Backspace,
        "ESC" | "ESCAPE" => KeyCode::Escape,
        "UP" => KeyCode::ArrowUp,
        "DOWN" => KeyCode::ArrowDown,
        "LEFT" => KeyCode::ArrowLeft,
        "RIGHT" => KeyCode::ArrowRight,
        "LSHIFT" => KeyCode::ShiftLeft,
        "RSHIFT" => KeyCode::ShiftRight,
        "LCTRL" => KeyCode::ControlLeft,
        "RCTRL" => KeyCode::ControlRight,
        "LALT" => KeyCode::AltLeft,
        "RALT" => KeyCode::AltRight,
        "INSERT" => KeyCode::Insert,
        "DELETE" => KeyCode::Delete,
        "HOME" => KeyCode::Home,
        "END" => KeyCode::End,
        "PAGEUP" => KeyCode::PageUp,
        "PAGEDOWN" => KeyCode::PageDown,
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "F11" => KeyCode::F11,
        "F12" => KeyCode::F12,
        _ => return None,
    })
}

impl PlayMode {
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Play => "PLAY",
        }
    }
}

struct App {
    browser: song_select::Browser,
    detail_worker: song_select::DetailWorker,
    local_library: Library,
    external_library: library_source::ExternalLibrary,
    playing_map_id: Option<String>,
    updater: updater::Updater,
    config: Config,
    replay: ManiaReplay,
    play_state: ManiaPlayState,
    health: ManiaHealthState,
    health_sequence: u64,
    hud_score: ManiaScoreState,
    hud_sequence: u64,
    hud_last_update: Instant,
    combo_change_time: Option<f64>,
    judgement: Option<JudgementVisual>,
    mods: GameplayMods,
    results: Option<ResultsData>,
    failed: bool,
    failed_time: Option<f64>,
    health_last_update: Instant,
    mode: PlayMode,
    auto_frame_index: usize,
    auto_pressed: Vec<i32>,
    manual_pressed: Vec<bool>,
    song_start: f64,
    intro_delay: f64,
    intro_started_at: Option<Instant>,
    pending_start: Option<Instant>,
    paused_at: Instant,
    resume_started: Option<Instant>,
    mouse_down: bool,
    selected_song_since_boot: bool,
    menu_theme: menu_music::MenuTheme,
    label: String,
    background_path: Option<PathBuf>,
    map_audio_path: Option<PathBuf>,
    audio: Option<AudioPlayer>,
    preview_audio: Option<AudioPlayer>,
    preview_pack: Option<usize>,
    preview_difficulty: Option<usize>,
    preview_volume: f32,
    preview_fade_out_started: Option<Instant>,
    preview_fade_in_started: Option<Instant>,
    screen_transition: Option<(Instant, u64)>,
    transition_serial: u64,
    library: Library,
    screen: Screen,
    selected_pack: usize,
    selected_difficulty: usize,
    ui_assets: Option<UiAssets>,
    ui_hotspots: Vec<ui::Hotspot>,
    paused_time: Option<f64>,
    pointer: (f32, f32),
    settings: Settings,
    capturing_key: Option<(usize, usize)>,
    /// Waiting for a new volume key: true for "up", false for "down".
    capturing_volume: Option<bool>,
    volume_toast: Option<Instant>,
    /// What the current UI atlas was built from, to avoid rebuilding it.
    ui_key: String,
    slow_wallpaper_fade: bool,
    preview_skin: Option<Skin>,
    preview_skin_keys: Option<usize>,
    frame_stats: FrameStats,
    input_test: input_test::InputTest,
    keybind_notice: Option<String>,
    pending_skin: Option<PathBuf>,
    content_importer: content_import::ContentImporter,
    skin_prompt_return: Screen,
    resume_after_skin_prompt: bool,
    mode_return_screen: Screen,
    last_frame: Option<Instant>,
    skin: Option<Skin>,
    skin_folder: Option<PathBuf>,
    pending_skin_atlas: Option<SkinAtlas>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    clock_start: Option<Instant>,
    clock_map_offset: f64,
    resolution_index: usize,
    scroll_speed: f64,
    fps_frames: u32,
    fps_last_update: Instant,
    fps: f32,
    sounds: Option<SoundEffects>,
    hovered: Option<UiAction>,
    last_input: Instant,
    idle_delay: Duration,
    screensaver: Option<Screensaver>,
    /// When the menu started fading back in after the screensaver.
    woke_at: Option<Instant>,
    /// Set when the last note is judged; the results follow shortly.
    chart_ended: Option<Instant>,
    results_shown: Option<Instant>,
    leaving_results: Option<(Instant, UiAction)>,
    /// When the current screen started fading in.
    arrived: Option<Instant>,
    profiles: Profiles,
    /// Plays of the highlighted chart, newest first.
    map_records: Vec<(usize, profiles::Record)>,
    record_scroll: usize,
    /// Key presses of the play in progress.
    input_log: Vec<profiles::Input>,
    /// The play shown on the results screen, if its replay is available.
    last_replay: Option<Replay>,
    watching: Option<Watching>,
    pause_count: u32,
    paused_seconds: f64,
    /// Pauses of the play on screen, when it has a saved record.
    shown_pauses: Option<Option<(u32, f64)>>,
    pause_info_open: bool,
    /// First visible row after mouse-wheel scrolling; `None` follows the pick.
    pack_scroll: Option<usize>,
    difficulty_scroll: Option<usize>,
    viewing_record: bool,
    name_input: Option<(bool, String)>,
}

impl App {
    fn new(
        config: Config,
        game: LoadedGame,
        library: Library,
        screen: Screen,
        settings: Settings,
    ) -> Self {
        let resolution_index = RESOLUTIONS
            .iter()
            .position(|resolution| *resolution == config.resolution)
            .unwrap_or(0);
        let column_count = game.beatmap.total_columns().max(1) as usize;
        let play_state = ManiaPlayState::new(game.beatmap);
        let health = ManiaHealthState::new_with_mods(play_state.beatmap(), config.mods);
        let hud_score = ManiaScoreState::new(play_state.beatmap());
        let mods = config.mods;
        let mode = if config.auto {
            PlayMode::Auto
        } else {
            PlayMode::Play
        };
        let skin_folder = config.skin.clone();
        let (skin, pending_skin_atlas) = match config.skin.as_deref() {
            Some(path) => match Skin::load(path, column_count) {
                Ok(loaded) => {
                    for warning in &loaded.warnings {
                        eprintln!("skin warning: {warning}");
                    }
                    println!(
                        "skin: {}K mania loaded (hit position {:.1}/768, atlas {}x{})",
                        column_count,
                        loaded.skin.hit_position,
                        loaded.skin.atlas_width,
                        loaded.skin.atlas_height
                    );
                    (Some(loaded.skin), Some(loaded.atlas))
                }
                Err(error) => {
                    eprintln!("skin load failed: {error:#}");
                    (None, None)
                }
            },
            None => (None, None),
        };

        let audio = match &game.audio_path {
            Some(path) => match AudioPlayer::new(path.clone()) {
                Ok(player) => {
                    println!("audio output: {}", path.display());
                    Some(player)
                }
                Err(error) => {
                    eprintln!("audio unavailable: {error:#}");
                    None
                }
            },
            None => None,
        };

        audio::set_master_volume(settings.volume);
        audio::set_effects_volume(settings.effects_volume);
        let mut external_library = library_source::ExternalLibrary::default();
        if settings.osu_songs.is_some() { external_library.set_source(settings.osu_songs.clone()); }
        Self {
            browser: song_select::Browser::default(),
            detail_worker: song_select::DetailWorker::default(),
            local_library: library.clone(),
            external_library,
            playing_map_id: game.map_id,
            updater: updater::Updater::default(),
            sounds: SoundEffects::new(),
            hovered: None,
            last_input: Instant::now(),
            idle_delay: screensaver::random_delay(),
            screensaver: None,
            woke_at: None,
            chart_ended: None,
            results_shown: None,
            leaving_results: None,
            arrived: None,
            profiles: Profiles::load(storage::profiles_dir(), &settings.profile),
            map_records: Vec::new(),
            record_scroll: 0,
            input_log: Vec::new(),
            last_replay: None,
            watching: None,
            pause_count: 0,
            paused_seconds: 0.0,
            shown_pauses: None,
            pause_info_open: false,
            pack_scroll: None,
            difficulty_scroll: None,
            viewing_record: false,
            name_input: None,
            scroll_speed: settings.scroll_speed,
            config,
            replay: game.replay,
            play_state,
            health,
            health_sequence: 0,
            hud_score,
            hud_sequence: 0,
            hud_last_update: Instant::now(),
            combo_change_time: None,
            judgement: None,
            mods,
            results: None,
            failed: false,
            failed_time: None,
            health_last_update: Instant::now(),
            mode,
            auto_frame_index: 0,
            auto_pressed: Vec::new(),
            manual_pressed: vec![false; column_count],
            song_start: game.song_start,
            intro_delay: game.intro_delay,
            intro_started_at: None,
            pending_start: None,
            paused_at: Instant::now(),
            resume_started: None,
            mouse_down: false,
            selected_song_since_boot: screen == Screen::Gameplay,
            menu_theme: menu_music::MenuTheme::default(),
            label: game.label,
            background_path: game.background_path,
            map_audio_path: game.audio_path,
            audio,
            preview_audio: None,
            preview_pack: None,
            preview_difficulty: None,
            preview_volume: 0.0,
            preview_fade_out_started: None,
            preview_fade_in_started: None,
            screen_transition: None,
            transition_serial: 0,
            library,
            screen,
            selected_pack: 0,
            selected_difficulty: 0,
            ui_assets: None,
            ui_hotspots: Vec::new(),
            paused_time: None,
            pointer: (0.0, 0.0),
            settings,
            capturing_key: None,
            capturing_volume: None,
            volume_toast: None,
            ui_key: String::new(),
            slow_wallpaper_fade: false,
            preview_skin: None,
            preview_skin_keys: None,
            frame_stats: FrameStats::default(),
            input_test: Default::default(),
            keybind_notice: None,
            pending_skin: None,
            content_importer: content_import::ContentImporter::default(),
            skin_prompt_return: Screen::MainMenu,
            resume_after_skin_prompt: false,
            mode_return_screen: Screen::MainMenu,
            last_frame: None,
            skin,
            skin_folder,
            pending_skin_atlas,
            window: None,
            renderer: None,
            clock_start: None,
            clock_map_offset: 0.0,
            resolution_index,
            fps_frames: 0,
            fps_last_update: Instant::now(),
            fps: 0.0,
        }
    }

    fn current_time(&self) -> f64 {
        if let Some(paused) = self.paused_time {
            return paused;
        }
        let Some(clock_start) = self.clock_start else {
            // Before the song starts the clock counts up to song_start, the
            // same time the notes are drawn at, so early presses are judged
            // against what the player sees.
            return match self.intro_started_at {
                Some(started) => {
                    let left = self.intro_delay - started.elapsed().as_secs_f64() * 1000.0;
                    self.song_start - left.max(0.0) * self.mods.rate
                }
                None => self.song_start,
            };
        };

        self.song_start
            + self.clock_map_offset
            + clock_start.elapsed().as_secs_f64() * 1000.0 * self.mods.rate
    }

    fn transition_blackout(&self) -> Option<f32> {
        let (started, _) = self.screen_transition?;
        let elapsed = started.elapsed().as_secs_f32();
        // A soft ease-out dim, not a hard cut to black.
        (elapsed < 0.30).then(|| 0.6 * (1.0 - elapsed / 0.30).clamp(0.0, 1.0).powi(2))
    }

    fn start_transition(&mut self) {
        self.transition_serial = self.transition_serial.wrapping_add(1);
        self.screen_transition = Some((Instant::now(), self.transition_serial));
    }

    fn begin_song_preview(&mut self) {
        self.finish_browser_scrub();
        self.selected_song_since_boot = true;
        if !self.browser.paused { self.menu_theme.suspend(); }
        // Take the menu's player back first, and never restart the same file.
        self.hand_over_song();
        let wanted = self
            .library
            .difficulty(self.selected_pack, self.selected_difficulty)
            .and_then(|difficulty| parse_map_audio_file(&difficulty.osu_path));
        if self
            .preview_audio
            .as_ref()
            .is_some_and(|audio| audio.is_playing() && wanted.as_deref() == Some(audio.path()))
        {
            self.preview_pack = Some(self.selected_pack);
            self.preview_difficulty = Some(self.selected_difficulty);
            self.preview_fade_out_started = None;
            return;
        }
        let Some(pack) = self.library.packs.get(self.selected_pack) else {
            return;
        };
        let Some(difficulty) = pack.difficulties.get(self.selected_difficulty) else {
            return;
        };
        if self.preview_pack == Some(self.selected_pack)
            && self.preview_difficulty == Some(self.selected_difficulty)
            && self.preview_audio.is_some()
        {
            return;
        }
        self.preview_pack = Some(self.selected_pack);
        self.preview_difficulty = Some(self.selected_difficulty);
        self.preview_audio = None;
        self.preview_volume = 0.0;
        self.preview_fade_out_started = None;
        self.preview_fade_in_started = Some(Instant::now());

        let audio_file = parse_map_audio_file(&difficulty.osu_path);
        let Some(audio_path) = audio_file else {
            return;
        };
        match AudioPlayer::new(audio_path) {
            Ok(mut player) => {
                player.set_volume(0.0);
                let preview_start = (difficulty.length_ms as f64 * 0.30).min(30_000.0);
                if let Err(error) = player.start_paused(preview_start, self.mods.rate) {
                    eprintln!("song preview failed: {error:#}");
                } else {
                    if !self.browser.paused { player.resume(); }
                    self.preview_audio = Some(player);
                }
            }
            Err(error) => eprintln!("song preview unavailable: {error:#}"),
        }
    }

    fn stop_song_preview(&mut self) {
        self.preview_audio = None;
        self.preview_pack = None;
        self.preview_difficulty = None;
        self.preview_volume = 0.0;
        self.preview_fade_out_started = None;
        self.preview_fade_in_started = None;
    }

    fn update_song_preview(&mut self) {
        self.hand_over_song();
        if self.screen == Screen::SongSelect && self.browser.rows.is_empty() {
            self.stop_song_preview();
            return;
        }
        // Another difficulty using the same audio file keeps the song going.
        if self.screen == Screen::SongSelect
            && (self.preview_pack != Some(self.selected_pack)
                || self.preview_difficulty != Some(self.selected_difficulty))
        {
            let wanted = self
                .library
                .difficulty(self.selected_pack, self.selected_difficulty)
                .and_then(|difficulty| parse_map_audio_file(&difficulty.osu_path));
            if self
                .preview_audio
                .as_ref()
                .is_some_and(|audio| wanted.as_deref() == Some(audio.path()))
            {
                self.preview_pack = Some(self.selected_pack);
                self.preview_difficulty = Some(self.selected_difficulty);
                self.preview_fade_out_started = None;
            }
        }
        if self.screen == Screen::SongSelect
            && self.preview_fade_out_started.is_some()
            && self.preview_audio.is_none()
            && (self.preview_pack.is_none() || self.preview_difficulty.is_none())
        {
            self.preview_fade_out_started = None;
            self.begin_song_preview();
            return;
        }
        if self.screen == Screen::SongSelect
            && (self.preview_pack != Some(self.selected_pack)
                || self.preview_difficulty != Some(self.selected_difficulty))
            && self.preview_audio.is_some()
        {
            if self.preview_fade_out_started.is_none() {
                self.preview_fade_out_started = Some(Instant::now());
            }
            self.preview_pack = None;
            self.preview_difficulty = None;
        }
        let should_play =
            self.screen == Screen::SongSelect && !self.failed && self.results.is_none();
        if !should_play {
            if self.preview_audio.is_some() && self.preview_fade_out_started.is_none() {
                self.preview_fade_out_started = Some(Instant::now());
            }
            if let Some(audio) = &mut self.preview_audio {
                audio.set_volume(0.0);
            }
            if self.screen != Screen::SongSelect {
                self.stop_song_preview();
            }
            return;
        }
        if self.preview_audio.is_none()
            && self.preview_pack != Some(self.selected_pack)
            && self.pending_start.is_none()
        {
            self.begin_song_preview();
        }
        let Some(audio) = &mut self.preview_audio else {
            return;
        };
        if let Some(fade_started) = self.preview_fade_out_started {
            let elapsed = fade_started.elapsed().as_secs_f32();
            let fade = (0.22 - elapsed).max(0.0) / 0.22;
            audio.set_volume(self.preview_volume * fade);
            if elapsed >= 0.22 {
                self.preview_audio = None;
                self.preview_fade_out_started = None;
                self.preview_volume = 0.0;
                if self.screen == Screen::SongSelect {
                    self.begin_song_preview();
                }
            }
        } else if let Some(fade_started) = self.preview_fade_in_started {
            let elapsed = fade_started.elapsed().as_secs_f32();
            self.preview_volume = (elapsed / 0.28).clamp(0.0, 1.0);
            audio.set_volume(self.preview_volume);
            if elapsed >= 0.28 {
                self.preview_fade_in_started = None;
            }
        } else {
            // Apply live 1% volume changes even after the preview fade ends.
            audio.set_volume(self.preview_volume);
        }
    }

    fn update_menu_music(&mut self) {
        let in_menu = self.screen != Screen::Gameplay || self.viewing_record;
        let song_audible = self.preview_audio.as_ref().into_iter().chain(self.audio.as_ref())
            .any(|audio| audio.is_playing() && !audio.is_paused());
        let song_stopped = self.preview_audio.as_ref().into_iter().chain(self.audio.as_ref())
            .any(|audio| !audio.is_playing());
        let allowed = menu_music::theme_allowed(in_menu, self.selected_song_since_boot,
            self.browser.paused || song_stopped, song_audible, self.browser.scrubbing());
        // The theme has its own persistent player, never the selected song's
        // player. No ducked overlap: it is either paused/silent or fading in.
        let path = if allowed && self.menu_theme.needs_path() { menu_theme_file() } else { None };
        self.menu_theme.update(allowed, path.as_deref(), Instant::now());
        if let Some(audio) = &mut self.audio {
            audio.set_volume(1.0);
        }
    }

    fn intro_remaining(&self) -> Option<f64> {
        let started = self.intro_started_at?;
        if self.clock_start.is_some() {
            return None;
        }
        Some((self.intro_delay - started.elapsed().as_secs_f64() * 1000.0).max(0.0))
    }

    fn update_intro(&mut self) {
        if self.screen != Screen::Gameplay
            || self.paused_time.is_some()
            || self.failed
            || self.results.is_some()
        {
            return;
        }
        let Some(started) = self.intro_started_at else {
            return;
        };
        if started.elapsed().as_secs_f64() * 1000.0 < self.intro_delay {
            return;
        }

        self.intro_started_at = None;
        self.clock_start = Some(Instant::now());
        if let Some(audio) = &mut self.audio {
            if let Err(error) = audio.start(self.song_start, self.mods.rate) {
                eprintln!("audio start failed: {error:#}");
            }
        }
    }

    fn clamp_selection(&mut self) {
        if self.library.packs.is_empty() {
            self.selected_pack = 0;
            self.selected_difficulty = 0;
            return;
        }
        self.selected_pack = self.selected_pack.min(self.library.packs.len() - 1);
        let count = self.library.packs[self.selected_pack].difficulties.len();
        self.selected_difficulty = if count == 0 {
            0
        } else {
            self.selected_difficulty.min(count - 1)
        };
    }

    fn rebuild_browser(&mut self) {
        if self.screen != Screen::SongSelect { return; }
        if let Some((p, d)) = self.browser.rebuild(&self.library, (self.selected_pack, self.selected_difficulty)) {
            let changed = (p, d) != (self.selected_pack, self.selected_difficulty);
            if changed { self.finish_browser_scrub(); }
            self.selected_pack = p; self.selected_difficulty = d;
            // Search/filter fallback must select its audio immediately too:
            // otherwise a fast detail result could seek the old fading song.
            if changed { self.begin_song_preview(); }
        } else {
            self.browser.requested = None;
            self.browser.detail = None;
        }
    }

    fn select_browser_chart(&mut self, p: usize, d: usize) {
        if self.pending_start.is_some() || !self.browser.rows.contains(&(p, d)) { return; }
        if (p, d) != (self.selected_pack, self.selected_difficulty) {
            self.finish_browser_scrub();
            self.menu_theme.suspend();
            self.selected_pack = p; self.selected_difficulty = d;
            self.record_scroll = 0;
            self.browser.paused = false;
            if let Some(audio) = &mut self.preview_audio { audio.resume(); }
            self.browser.reveal((p, d));
            self.rebuild_ui();
            self.begin_song_preview();
        }
    }

    fn browser_position(&self) -> f64 {
        if let Some(target) = self.browser.scrub_target() { return target; }
        self.preview_audio.as_ref().and_then(AudioPlayer::position_ms)
            .unwrap_or_else(|| self.browser.visual_time(self.mods.rate))
    }

    fn seek_browser_transport(&mut self, target: f64) {
        if self.seek_browser(target) {
            self.browser.transport_chart = self.library.difficulty(self.selected_pack, self.selected_difficulty)
                .map(|map| map.map_id.clone());
        }
    }

    fn begin_browser_scrub(&mut self, percent: u8) {
        if self.screen != Screen::SongSelect || self.browser.rows.is_empty() { return; }
        self.menu_theme.suspend();
        if let Some(audio) = &mut self.preview_audio { audio.pause(); }
        self.browser.begin_scrub();
        self.browser.transport_chart = self.library.difficulty(self.selected_pack, self.selected_difficulty)
            .map(|map| map.map_id.clone());
        self.drag_browser_scrub(percent);
    }

    fn drag_browser_scrub(&mut self, percent: u8) {
        let length = self.library.difficulty(self.selected_pack, self.selected_difficulty)
            .map_or(0.0, |map| map.length_ms as f64);
        self.browser.move_scrub(length * f64::from(percent.min(100)) / 100.0);
    }

    fn finish_browser_scrub(&mut self) {
        let Some(target) = self.browser.end_scrub() else { return; };
        self.seek_browser_transport(target);
        if !self.browser.paused {
            self.menu_theme.suspend();
            if let Some(audio) = &mut self.preview_audio { audio.resume(); }
        }
        self.browser.preview_started = Some(Instant::now());
    }

    fn seek_browser(&mut self, target: f64) -> bool {
        if !self.browser.audio_paused() { self.menu_theme.suspend(); }
        let length = self.library.difficulty(self.selected_pack, self.selected_difficulty)
            .map_or(0.0, |map| map.length_ms as f64);
        let target = target.clamp(0.0, length.max(0.0));
        if let Some(audio) = &mut self.preview_audio {
            if !audio.is_playing() {
                if let Err(error) = audio.start_paused(0.0, self.mods.rate) {
                    self.browser.error = Some(format!("Cannot restart this audio: {error}"));
                    self.browser.loop_unavailable = true;
                    return false;
                }
            }
            if let Err(error) = audio.seek_ms(target) {
                self.browser.error = Some(format!("Cannot seek this audio: {error}"));
                self.browser.loop_unavailable = true;
                return false;
            }
            if self.browser.audio_paused() { audio.pause(); } else { audio.resume(); }
        }
        self.browser.loop_unavailable = false;
        self.browser.preview_offset = target;
        self.browser.preview_started = Some(Instant::now());
        true
    }

    fn update_browser(&mut self) {
        if self.screen != Screen::SongSelect || self.pending_start.is_some() || self.browser.rows.is_empty() { return; }
        let Some(map) = self.library.difficulty(self.selected_pack, self.selected_difficulty) else { return; };
        let selected_id = map.map_id.clone();
        if self.browser.requested.as_ref() != Some(&selected_id) {
            self.browser.requested = Some(selected_id.clone());
            self.browser.detail = None; self.browser.error = None;
            self.browser.preview_fade.reset();
            self.browser.loop_unavailable = false;
            if self.browser.transport_chart.as_ref() != Some(&selected_id) {
                self.browser.transport_chart = None;
                self.browser.preview_offset = map.length_ms as f64 * 0.5;
                self.browser.preview_started = Some(Instant::now());
            }
            self.detail_worker.submit(selected_id.clone(), map.osu_path.clone());
            self.browser.loading = Some(selected_id.clone());
        }
        if let Some((id, result)) = self.detail_worker.poll() {
            self.browser.loading = None;
            match result {
                Ok(detail) => {
                    for map in self.library.packs.iter_mut().flat_map(|pack| &mut pack.difficulties) {
                        if map.map_id == id { map.stars = Some(detail.stars); }
                    }
                    if id == selected_id {
                        let initial_time = self.browser.initial_preview_time(&detail);
                        self.browser.detail = Some(detail);
                        if self.browser.chart_view {
                            if let Some(time) = initial_time { self.seek_browser(time); }
                        }
                    }
                }
                Err(error) => {
                    self.browser.failed_details.insert(id.clone());
                    if id == selected_id { self.browser.error = Some(error); }
                }
            }
        }
        // Rate only the four visible cards, one at a time, after the selected
        // chart is ready. Never restore the old eager whole-library rating scan.
        if self.browser.loading.is_none() {
            if let Some(map) = self.browser.rows.iter().skip(self.browser.first).take(song_select::ROWS)
                .filter_map(|&(p, d)| self.library.difficulty(p, d))
                .find(|map| map.stars.is_none() && !self.browser.failed_details.contains(&map.map_id)) {
                self.detail_worker.submit(map.map_id.clone(), map.osu_path.clone());
                self.browser.loading = Some(map.map_id.clone());
            }
        }
        if !self.browser.audio_paused()
            && self.preview_audio.as_ref().is_some_and(|audio| audio.is_playing() && audio.is_paused()) {
            self.menu_theme.suspend();
        }
        if let Some(audio) = &mut self.preview_audio {
            audio.set_speed(self.mods.rate);
            if self.browser.audio_paused() { audio.pause(); } else if audio.is_paused() { audio.resume(); }
        }
        if self.browser.chart_view { self.ensure_preview_skin(); }
        if self.browser.chart_view && !self.browser.audio_paused() && !self.browser.loop_unavailable {
            if let Some(detail) = &self.browser.detail {
                let position = self.browser_position();
                let audio_ended = self.preview_audio.as_ref().is_some_and(|audio| !audio.is_playing());
                let manually_seeked = self.browser.transport_chart.as_ref() == Some(&detail.id);
                if audio_ended && position < detail.middle + 250.0 && !manually_seeked {
                    self.browser.error = Some("Audio ended before the preview segment; seeking may be unsupported.".into());
                    self.browser.loop_unavailable = true;
                } else if let Some(time) = self.browser.loop_restart(detail, position, audio_ended) {
                    self.seek_browser(time);
                }
            }
        }
    }

    fn ensure_preview_skin(&mut self) {
        let Some(keys) = self.browser.detail.as_ref().map(|detail| detail.keys) else { return; };
        if self.preview_skin_keys == Some(keys) { return; }
        self.preview_skin_keys = Some(keys);
        self.preview_skin = None;
        let loaded = default_skin().ok_or_else(|| anyhow!("Foxy skin is unavailable"))
            .and_then(|folder| Skin::load(&folder, keys));
        match loaded {
            Ok(loaded) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.clear_results_atlas();
                    if let Err(error) = renderer.set_gameplay_atlas(loaded.atlas) {
                        self.browser.error = Some(format!("Preview skin upload failed: {error}"));
                        return;
                    }
                }
                self.preview_skin = Some(loaded.skin);
            }
            Err(error) => self.browser.error = Some(format!("Foxy preview unavailable: {error}")),
        }
    }

    fn rebuild_ui(&mut self) {
        let folder = self.skin_folder.clone().or_else(default_skin);
        let Some(folder) = folder else {
            eprintln!("menu unavailable: no skin folder");
            return;
        };
        self.clamp_selection();
        self.rebuild_browser();
        if self.screen == Screen::Gameplay {
            // Gameplay/replays can replace the shared GPU skin atlas.
            self.preview_skin_keys = None;
            self.preview_skin = None;
        }
        if !matches!(self.screen, Screen::MainMenu | Screen::SongSelect | Screen::Gameplay) {
            if let Some(renderer) = &mut self.renderer { renderer.clear_background_fade(); }
        }
        let background = match self.screen {
            Screen::MainMenu
            | Screen::Settings
            | Screen::LibrarySettings
            | Screen::KeyBinds
            | Screen::Profiles
            | Screen::SkinPrompt => {
                self.settings.wallpaper.clone()
            }
            Screen::SongSelect | Screen::ModeSelect => self
                .library
                .difficulty(self.selected_pack, self.selected_difficulty)
                .and_then(|difficulty| difficulty.background_path.clone()),
            Screen::Gameplay => self.background_path.clone(),
        };

        if self.screen == Screen::SongSelect {
            self.refresh_records();
        }
        let avatars: Vec<Option<PathBuf>> =
            self.profiles.list.iter().map(|p| p.avatar.clone()).collect();
        // Decoding the art and fonts takes a long time on a slow PC, and most
        // clicks change nothing in it, so only rebuild when a source changes.
        let stamp = |path: &Path| {
            let modified = fs::metadata(path).and_then(|data| data.modified()).ok();
            format!("{}@{modified:?};", path.display())
        };
        let mut key = stamp(&folder);
        key.extend(background.as_deref().map(stamp));
        for avatar in &avatars {
            key.push('|');
            key.extend(avatar.as_deref().map(stamp));
        }
        if self.renderer.is_some() && self.ui_assets.is_some() && key == self.ui_key {
            self.slow_wallpaper_fade = false;
            return;
        }
        self.ui_key = if self.renderer.is_some() {
            key
        } else {
            String::new()
        };
        match UiAssets::build(&folder, background.as_deref(), &avatars) {
            Ok(assets) => {
                if let Some(renderer) = &mut self.renderer {
                    let atlas = assets.atlas_for_upload();
                    let previous = if self.slow_wallpaper_fade {
                        self.ui_assets.as_ref().map(|old| ui::build_gameplay_background(old,
                            if self.screen == Screen::MainMenu { self.settings.background_brightness } else { 0.6 },
                            1366.0, 768.0))
                    } else { None };
                    if let Err(error) = renderer.set_ui_atlas_with_fade(atlas, previous) {
                        eprintln!("UI atlas upload failed: {error:#}");
                        return;
                    }
                }
                self.ui_assets = Some(assets);
                self.slow_wallpaper_fade = false;
            }
            Err(error) => eprintln!("UI assets unavailable: {error:#}"),
        }
    }

    fn start_song(&mut self, difficulty: &library::SongDifficulty) -> Result<()> {
        self.finish_browser_scrub();
        self.menu_theme.suspend();
        self.selected_song_since_boot = true;
        let game = load_game_source(Some(&difficulty.osu_path), None)?;
        anyhow::ensure!(game.map_id.as_deref() == Some(difficulty.map_id.as_str()),
            "chart changed since scan; rescan the beatmap library before playing");
        // Reuse the already-loaded gameplay map. External indexing deliberately
        // does not decode every chart merely to fill the star-rating badge.
        if difficulty.stars.is_none() {
            let rating = oztapm_engine::mania_star::star_rating(&game.beatmap);
            for map in self.library.packs.iter_mut().flat_map(|pack| &mut pack.difficulties) {
                if map.map_id == difficulty.map_id { map.stars = Some(rating); }
            }
        }
        let key_count = game.beatmap.total_columns().max(1) as usize;
        let folder = self.skin_folder.clone().or_else(default_skin);

        let (skin, skin_atlas) = if let Some(folder) = &folder {
            match Skin::load(folder, key_count) {
                Ok(loaded) => {
                    for warning in &loaded.warnings {
                        eprintln!("skin warning: {warning}");
                    }
                    println!(
                        "skin: {}K mania loaded (hit position {:.1}/768, atlas {}x{})",
                        key_count,
                        loaded.skin.hit_position,
                        loaded.skin.atlas_width,
                        loaded.skin.atlas_height
                    );
                    (Some(loaded.skin), Some(loaded.atlas))
                }
                Err(error) => {
                    eprintln!("skin load failed: {error:#}");
                    (None, None)
                }
            }
        } else {
            (None, None)
        };

        let audio = match &game.audio_path {
            Some(path) => match AudioPlayer::new(path.clone()) {
                Ok(player) => {
                    println!("audio output: {}", path.display());
                    Some(player)
                }
                Err(error) => {
                    eprintln!("audio unavailable: {error:#}");
                    None
                }
            },
            None => None,
        };

        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
            if let Some(atlas) = skin_atlas {
                if let Err(error) = renderer.set_gameplay_atlas(atlas) {
                    eprintln!("gameplay atlas upload failed: {error:#}");
                }
            }
        }

        self.playing_map_id = game.map_id;
        self.replay = game.replay;
        self.play_state = ManiaPlayState::new(game.beatmap);
        self.song_start = game.song_start;
        self.intro_delay = game.intro_delay;
        self.label = game.label;
        self.background_path = game.background_path;
        self.map_audio_path = game.audio_path;
        self.audio = audio;
        self.skin = skin;
        self.skin_folder = folder;
        self.screen = Screen::Gameplay;
        self.paused_time = None;
        self.results = None;
        self.failed = false;
        self.rebuild_ui();
        self.restart_playback();
        Ok(())
    }

    fn start_selected_song(&mut self) {
        let Some(difficulty) = self
            .library
            .difficulty(self.selected_pack, self.selected_difficulty)
            .cloned()
        else {
            eprintln!("no song selected");
            return;
        };
        if let Err(error) = self.start_song(&difficulty) {
            eprintln!("failed to start song: {error:#}");
        }
    }

    fn reload_skin(&mut self, folder: &Path) -> Result<()> {
        let key_count = self.play_state.beatmap().total_columns().max(1) as usize;
        let loaded = Skin::load(folder, key_count)?;
        for warning in &loaded.warnings {
            eprintln!("skin warning: {warning}");
        }
        println!(
            "skin: {}K mania loaded from {} (hit position {:.1}/768, atlas {}x{})",
            key_count,
            folder.display(),
            loaded.skin.hit_position,
            loaded.skin.atlas_width,
            loaded.skin.atlas_height
        );

        if let Some(renderer) = &mut self.renderer {
            if self.results.is_none() {
                renderer.clear_results_atlas();
            }
            renderer.set_gameplay_atlas(loaded.atlas)?;
        } else {
            self.pending_skin_atlas = Some(loaded.atlas);
        }
        self.skin = Some(loaded.skin);
        self.skin_folder = Some(folder.to_path_buf());
        Ok(())
    }

    fn apply_skin_folder(&mut self, folder: PathBuf) {
        self.skin_folder = Some(folder.clone());
        self.settings.skin = Some(folder.clone());
        self.settings.save();
        if let Err(error) = self.reload_skin(&folder) {
            // Never keep drawing the previous skin after switching.
            self.skin = None;
            eprintln!(
                "skin saved, but its mania section could not be loaded for the current key count: {error:#}"
            );
        }
        // A background import does not pass through the synchronous skin-picker
        // action, which already refreshed the UI. Refresh menus here as well.
        self.rebuild_ui();
    }

    fn begin_skin_prompt(&mut self, path: PathBuf) {
        if self.screen == Screen::SkinPrompt {
            self.pending_skin = Some(path);
            self.rebuild_ui();
            return;
        }

        let return_screen = self.screen;
        let paused_for_prompt = self.screen == Screen::Gameplay
            && self.results.is_none()
            && self.paused_time.is_none();
        if paused_for_prompt {
            self.pause_gameplay();
        }

        self.skin_prompt_return = return_screen;
        self.resume_after_skin_prompt = paused_for_prompt && self.paused_time.is_some();
        self.pending_skin = Some(path);
        self.screen = Screen::SkinPrompt;
        self.rebuild_ui();
    }

    fn finish_skin_prompt(&mut self, accept: bool) {
        let pending = self.pending_skin.take();
        let return_screen = self.skin_prompt_return;
        let should_resume = self.resume_after_skin_prompt;
        self.resume_after_skin_prompt = false;

        if accept {
            if let Some(path) = pending {
                self.content_importer.submit(path);
            }
        }

        self.screen = return_screen;
        self.rebuild_ui();
        if should_resume && self.screen == Screen::Gameplay {
            self.request_resume();
        }
    }

    fn import_dropped_map(&mut self, path: PathBuf) {
        self.content_importer.submit(path);
    }

    fn poll_content_imports(&mut self) {
        // Don't switch skins/screens halfway through the normal import prompt.
        if matches!(self.screen, Screen::SkinPrompt | Screen::Gameplay)
            || self.pending_start.is_some() || self.leaving_results.is_some() { return; }
        while let Some(imported) = self.content_importer.poll() {
            match imported {
                content_import::Imported::Skin(folder) => self.apply_skin_folder(folder),
                content_import::Imported::Map { folder, library } => self.finish_map_import(folder, library),
            }
        }
    }

    fn finish_map_import(&mut self, folder: PathBuf, library: Library) {
        self.local_library = library;
        self.merge_song_sources();
        if let Some(index) = self.library.pack_index_for_folder(&folder) {
            self.selected_pack = index;
            self.selected_difficulty = 0;
        }
        if self.screen != Screen::Gameplay {
            self.screen = Screen::SongSelect;
            self.rebuild_ui();
        }
        println!("map imported: {}", folder.display());
    }

    fn merge_song_sources(&mut self) {
        let selected = self.library.difficulty(self.selected_pack, self.selected_difficulty)
            .map(|map| map.map_id.clone());
        let ratings: std::collections::HashMap<_, _> = self.library.packs.iter()
            .flat_map(|pack| &pack.difficulties)
            .filter_map(|map| map.stars.map(|stars| (map.map_id.clone(), stars))).collect();
        self.library = self.local_library.with_external(&self.external_library.current);
        for map in self.library.packs.iter_mut().flat_map(|pack| &mut pack.difficulties) {
            if map.stars.is_none() { map.stars = ratings.get(&map.map_id).copied(); }
        }
        if let Some((pack, difficulty)) = self.library.packs.iter().enumerate().find_map(|(p, pack)| {
            pack.difficulties.iter().position(|map| Some(&map.map_id) == selected.as_ref()).map(|d| (p, d))
        }) {
            self.selected_pack = pack;
            self.selected_difficulty = difficulty;
        } else {
            self.stop_song_preview();
            self.selected_pack = 0;
            self.selected_difficulty = 0;
        }
        self.pack_scroll = None;
        self.difficulty_scroll = None;
        self.clamp_selection();
    }

    fn choose_osu_songs(&mut self) {
        let mut dialog = rfd::FileDialog::new().set_title("Choose osu!'s Songs folder (read only; no copying)");
        if let Some(path) = &self.settings.osu_songs { dialog = dialog.set_directory(path); }
        if let Some(window) = &self.window { dialog = dialog.set_parent(window.as_ref()); }
        let picked = dialog.pick_folder();
        self.last_input = Instant::now();
        let Some(picked) = picked else { return; };
        let Some(path) = library_source::songs_folder(&picked) else {
            self.external_library.status = "Choose a regular osu! Songs folder, not a shortcut/junction.".into();
            return;
        };
        self.settings.osu_songs = Some(path.clone());
        self.settings.save();
        self.external_library.set_source(Some(path));
        self.merge_song_sources();
        self.rebuild_ui();
    }

    fn handle_dropped_file(&mut self, path: PathBuf) {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "osz" | "osu" => self.import_dropped_map(path),
            "osk" => self.begin_skin_prompt(path),
            "png" | "jpg" | "jpeg" if self.screen != Screen::Gameplay => self.set_wallpaper(&path),
            _ => eprintln!(
                "ignored dropped file {} (supported: .osz, .osu, .osk)",
                path.display()
            ),
        }
    }

    fn go_to_main_menu(&mut self) {
        self.finish_browser_scrub();
        self.slow_wallpaper_fade = slow_wallpaper_transition(self.screen, Screen::MainMenu);
        self.end_watching();
        self.pending_start = None;
        self.resume_started = None;
        self.chart_ended = None;
        self.leaving_results = None;
        self.viewing_record = false;
        self.screen = Screen::MainMenu;
        self.start_transition();
        self.paused_time = None;
        self.results = None;
        self.failed = false;
        self.clock_start = None;
        self.intro_started_at = None;
        self.clock_map_offset = 0.0;
        self.capturing_key = None;
        self.capturing_volume = None;
        self.keybind_notice = None;
        // Keep the chosen song, including its paused state and position.
        // The menu theme is separate and is never assigned to self.audio.
        let chosen = self.preview_audio.take();
        self.stop_song_preview();
        if let Some(player) = chosen {
            self.audio = Some(player);
        }
        if !self.browser.paused { self.menu_theme.suspend(); }
        if let Some(audio) = &mut self.audio {
            if self.browser.paused { audio.pause(); } else { audio.resume(); }
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }
        self.rebuild_ui();
    }

    fn pause_gameplay(&mut self) {
        self.write_performance_log();
        if self.screen != Screen::Gameplay
            || self.chart_ended.is_some()
            || self.results.is_some()
            || self.failed
            || self.paused_time.is_some()
            || self.intro_started_at.is_some()
        {
            return;
        }
        let paused = self.current_time();
        self.paused_time = Some(paused);
        self.paused_at = Instant::now();
        self.resume_started = None;
        if let Some(audio) = &mut self.audio {
            audio.pause();
        }
    }

    /// Start the resume countdown; asking again cancels it.
    fn request_resume(&mut self) {
        if self.paused_time.is_some() {
            self.resume_started = match self.resume_started {
                Some(_) => None,
                None => Some(Instant::now()),
            };
        }
    }

    fn update_delayed_actions(&mut self) {
        if self.pending_start.map_or(false, |t| t.elapsed().as_secs_f32() >= 0.3) {
            self.pending_start = None;
            self.stop_song_preview();
            self.start_selected_song();
            self.arrived = Some(Instant::now());
        }
        // 0.2 s for the menu to fade out, then 2.4 s of counting.
        if self.resume_started.map_or(false, |t| t.elapsed().as_secs_f32() >= 2.6) {
            self.resume_started = None;
            self.resume_gameplay();
        }
    }

    fn resume_gameplay(&mut self) {
        let Some(paused) = self.paused_time.take() else {
            return;
        };
        self.pause_count += 1;
        self.paused_seconds += self.paused_at.elapsed().as_secs_f64();
        // Paused during the lead-in: count in again from the start.
        if self.intro_started_at.is_some() {
            self.intro_started_at = Some(Instant::now());
            return;
        }
        self.clock_map_offset = paused - self.song_start;
        self.clock_start = Some(Instant::now());
        if let Some(audio) = &mut self.audio {
            if let Err(error) = audio.start(paused, self.mods.rate) {
                eprintln!("audio resume failed: {error:#}");
            }
        }
    }

    fn handle_ui_action(&mut self, action: UiAction, event_loop: &ActiveEventLoop) {
        if self.pending_start.is_some() && !matches!(action, UiAction::MusicDown | UiAction::MusicUp) { return; }
        if matches!(
            action,
            UiAction::PauseResume
                | UiAction::PauseRetry
                | UiAction::PauseMainMenu
                | UiAction::ResultsRetry
                | UiAction::ResultsBack
                | UiAction::WatchReplay
                | UiAction::FailRetry
                | UiAction::FailBack
        ) {
            eprintln!(
                "overlay action: {:?} (paused={}, failed={}, results={})",
                action,
                self.paused_time.is_some(),
                self.failed,
                self.results.is_some()
            );
        }
        // Fade foreground controls out, change screens, then fade them in.
        if matches!(
            action,
            UiAction::ResultsRetry
                | UiAction::ResultsBack
                | UiAction::WatchReplay
                | UiAction::FailBack
                | UiAction::PlayGame
                | UiAction::BackToMenu
                | UiAction::OpenSettings
                | UiAction::OpenLibrary
                | UiAction::LibraryBack
                | UiAction::SettingsBack
                | UiAction::OpenKeyBinds
                | UiAction::KeyBindsBack
                | UiAction::OpenModeSelect
                | UiAction::ModeSelectBack
                | UiAction::OpenProfiles
                | UiAction::ProfilesBack
                | UiAction::PauseMainMenu
        ) {
            match self.leaving_results {
                None => {
                    self.play_sound(action_sound(action));
                    self.leaving_results = Some((Instant::now(), action));
                    return;
                }
                Some((since, _)) if since.elapsed().as_secs_f32() < FADE => return,
                Some(_) => {
                    self.leaving_results = None;
                    self.arrived = Some(Instant::now());
                }
            }
        } else {
            if !matches!(action, UiAction::BrightnessSet(_) | UiAction::VolumeSet(_) | UiAction::SeekSongPercent(_)) {
                self.play_sound(action_sound(action));
            }
        }
        // Leaving a saved result goes back to song select.
        if self.viewing_record
            && matches!(action, UiAction::ResultsRetry | UiAction::ResultsBack)
        {
            self.close_record();
            if action == UiAction::ResultsRetry {
                self.pending_start = Some(Instant::now());
            }
            return;
        }
        // Any other click cancels waiting for a volume key.
        self.capturing_volume = None;
        match action {
            UiAction::SelectChart(p, d) => self.select_browser_chart(p, d),
            UiAction::FilterKeys(keys) => {
                if self.screen == Screen::SongSelect && matches!(keys, 4 | 7) {
                    self.browser.toggle_keys(keys);
                    self.rebuild_ui();
                    if !self.browser.rows.is_empty() { self.begin_song_preview(); }
                }
            }
            UiAction::FocusSongSearch => self.browser.searching = true,
            UiAction::ToggleChartPreview => {
                self.browser.chart_view = !self.browser.chart_view;
                if self.browser.chart_view {
                    if let Some(time) = self.browser.detail.as_ref().and_then(|detail| self.browser.initial_preview_time(detail)) {
                        self.seek_browser(time);
                    }
                }
            }
            UiAction::ToggleMusicControls => self.browser.transport = !self.browser.transport,
            UiAction::ToggleSongPause => {
                self.finish_browser_scrub();
                self.browser.preview_offset = self.browser_position();
                self.browser.preview_started = Some(Instant::now());
                self.browser.paused = !self.browser.paused;
                if !self.browser.paused { self.menu_theme.suspend(); }
                if let Some(audio) = &mut self.preview_audio {
                    if self.browser.paused { audio.pause(); } else { audio.resume(); }
                }
                self.update_menu_music();
            }
            UiAction::SeekSong(delta) => self.seek_browser_transport(self.browser_position() + f64::from(delta)),
            UiAction::SeekSongPercent(percent) => {
                let length = self.library.difficulty(self.selected_pack, self.selected_difficulty)
                    .map_or(0.0, |map| map.length_ms as f64);
                self.seek_browser_transport(length * f64::from(percent.min(100)) / 100.0);
            }
            UiAction::OpenLibrary => {
                self.screen = Screen::LibrarySettings;
                self.start_transition();
                self.rebuild_ui();
            }
            UiAction::LibraryBack => {
                self.screen = Screen::Settings;
                self.start_transition();
                self.rebuild_ui();
            }
            UiAction::ChooseSongsFolder => self.choose_osu_songs(),
            UiAction::RescanSongs => self.external_library.rescan(),
            UiAction::DisconnectSongs => {
                self.settings.osu_songs = None;
                self.settings.save();
                self.external_library.set_source(None);
                self.merge_song_sources();
                self.rebuild_ui();
            }
            UiAction::CheckGithubUpdate => {
                if self.screen == Screen::MainMenu {
                    self.updater.check();
                }
            }
            UiAction::ToggleUpscroll => {
                self.settings.upscroll = !self.settings.upscroll;
                self.settings.save();
            }
            UiAction::MusicDown => self.step_volume(-1),
            UiAction::MusicUp => self.step_volume(1),
            UiAction::EffectsDown => self.step_effects(-1),
            UiAction::EffectsUp => self.step_effects(1),
            UiAction::BindVolumeUp => self.capturing_volume = Some(true),
            UiAction::BindVolumeDown => self.capturing_volume = Some(false),
            UiAction::SkinPrev => self.step_skin(-1),
            UiAction::SkinNext => self.step_skin(1),
            UiAction::OpenProfiles => {
                self.screen = Screen::Profiles;
                self.name_input = None;
                self.start_transition();
                self.rebuild_ui();
            }
            UiAction::ProfilesBack => {
                self.name_input = None;
                self.start_transition();
                self.go_to_main_menu();
            }
            UiAction::SelectProfile(index) => {
                if index < self.profiles.list.len() {
                    self.profiles.active = index;
                    self.name_input = None;
                    self.settings.profile = self.profiles.current().id.clone();
                    self.settings.save();
                }
            }
            UiAction::NewProfile => {
                if self.profiles.list.len() < profiles::MAX_PROFILES {
                    self.name_input = Some((true, String::new()));
                }
            }
            UiAction::RenameProfile => {
                self.name_input = Some((false, self.profiles.current().name.clone()));
            }
            UiAction::ChangeAvatar => {
                if let Some(path) = self.pick_picture("Choose a profile picture") {
                    self.profiles.set_avatar(&path);
                    self.rebuild_ui();
                }
            }
            UiAction::ViewRecord(index) => self.view_record(index),
            UiAction::WatchReplay => self.watch_replay(),
            UiAction::PauseInfo => self.pause_info_open = !self.pause_info_open,
            UiAction::VolumeSet(step) => self.set_volume(f64::from(step.min(100)) / 100.0),
            UiAction::ChooseWallpaper => self.choose_wallpaper(),
            UiAction::DefaultWallpaper => {
                self.settings.wallpaper = None;
                self.settings.save();
                self.rebuild_ui();
            }
            UiAction::PlayGame => {
                if self.library.packs.is_empty() {
                    return;
                }
                self.slow_wallpaper_fade = slow_wallpaper_transition(self.screen, Screen::SongSelect);
                self.screen = Screen::SongSelect;
                self.start_transition();
                self.clamp_selection();
                self.rebuild_ui();
                self.begin_song_preview();
            }
            UiAction::OpenSettings => {
                self.screen = Screen::Settings;
                self.start_transition();
                self.capturing_key = None;
                self.keybind_notice = None;
                self.rebuild_ui();
            }
            UiAction::OpenModeSelect => {
                if self.screen != Screen::ModeSelect {
                    self.mode_return_screen = self.screen;
                    self.screen = Screen::ModeSelect;
                    self.start_transition();
                    self.rebuild_ui();
                }
            }
            UiAction::SetManualPlay => {
                self.set_play_mode(false);
                self.rebuild_ui();
            }
            UiAction::CycleJudgement => {
                self.settings.judgement = (self.settings.judgement + 1) % 3;
                self.settings.save();
            }
            UiAction::SetAutoPlay => {
                self.set_play_mode(true);
                self.rebuild_ui();
            }
            UiAction::RateFineDown | UiAction::RateFineUp => {
                let step = if action == UiAction::RateFineUp { 0.05 } else { -0.05 };
                let rate = ((self.mods.rate + step) * 20.0).round() / 20.0;
                self.set_exact_rate(rate.clamp(MIN_RATE, MAX_RATE));
                self.rebuild_ui();
            }
            UiAction::RateStepDown => {
                self.step_play_rate(-1);
                self.rebuild_ui();
            }
            UiAction::RateStepUp => {
                self.step_play_rate(1);
                self.rebuild_ui();
            }
            UiAction::ModeSelectBack => {
                self.screen = self.mode_return_screen;
                self.start_transition();
                self.rebuild_ui();
            }
            UiAction::BrightnessSet(step) => {
                let target = f32::from(step.min(100)) / 100.0;
                let change = target - self.settings.background_brightness as f32;
                self.adjust_background_brightness(change as _);
            }
            UiAction::BrightnessDown => self.adjust_background_brightness(-0.01),
            UiAction::BrightnessUp => self.adjust_background_brightness(0.01),
            UiAction::Quit => event_loop.exit(),
            UiAction::ScrollSpeedDown => {
                self.change_scroll_speed(-1.0);
                self.rebuild_ui();
            }
            UiAction::ScrollSpeedUp => {
                self.change_scroll_speed(1.0);
                self.rebuild_ui();
            }
            UiAction::ResolutionPrev => {
                self.step_resolution(-1);
                self.rebuild_ui();
            }
            UiAction::ResolutionNext => {
                self.step_resolution(1);
                self.rebuild_ui();
            }
            UiAction::FrameRatePrev => {
                self.step_fps_cap(-1);
                self.rebuild_ui();
            }
            UiAction::FrameRateNext => {
                self.step_fps_cap(1);
                self.rebuild_ui();
            }
            UiAction::PacingPrev => {
                self.step_pacing(-1);
                self.rebuild_ui();
            }
            UiAction::PacingNext => {
                self.step_pacing(1);
                self.rebuild_ui();
            }
            UiAction::MenuFrameRatePrev => {
                self.step_menu_fps_cap(-1);
                self.rebuild_ui();
            }
            UiAction::MenuFrameRateNext => {
                self.step_menu_fps_cap(1);
                self.rebuild_ui();
            }
            UiAction::ToggleFullscreen => {
                self.toggle_fullscreen();
                self.rebuild_ui();
            }
            UiAction::OpenKeyBinds => {
                self.screen = Screen::KeyBinds;
                self.start_transition();
                self.capturing_key = None;
                self.keybind_notice = None;
                self.rebuild_ui();
            }
            UiAction::SettingsBack => {
                self.start_transition();
                self.go_to_main_menu();
            }
            UiAction::KeyBind4(column) => {
                if column < self.settings.keybinds_4k.len() {
                    self.capturing_key = Some((0, column));
                    self.keybind_notice = None;
                    self.rebuild_ui();
                }
            }
            UiAction::KeyBind7(column) => {
                if column < self.settings.keybinds_7k.len() {
                    self.capturing_key = Some((1, column));
                    self.keybind_notice = None;
                    self.rebuild_ui();
                }
            }
            UiAction::ResetKeyBinds => {
                self.settings.keybinds_4k = KEYS_4K;
                self.settings.keybinds_7k = KEYS_7K;
                self.capturing_key = None;
                self.keybind_notice = None;
                self.settings.save();
                self.rebuild_ui();
            }
            UiAction::KeyBindsBack => {
                if self.capturing_key.is_some() {
                    self.capturing_key = None;
                    self.keybind_notice = None;
                } else {
                    self.screen = Screen::Settings;
                    self.start_transition();
                    self.keybind_notice = None;
                }
                self.rebuild_ui();
            }
            UiAction::SkinImportAccept => self.finish_skin_prompt(true),
            UiAction::SkinImportCancel => self.finish_skin_prompt(false),
            UiAction::SelectPack(index) => {
                self.difficulty_scroll = None;
                if index < self.library.packs.len()
                    && (index != self.selected_pack || self.selected_difficulty != 0)
                {
                    self.selected_pack = index;
                    self.selected_difficulty = 0;
                    self.rebuild_ui();
                    self.begin_song_preview();
                }
            }
            UiAction::SelectDifficulty(index) => {
                let count = self
                    .library
                    .packs
                    .get(self.selected_pack)
                    .map(|pack| pack.difficulties.len())
                    .unwrap_or(0);
                if index < count && index != self.selected_difficulty {
                    self.selected_difficulty = index;
                    self.rebuild_ui();
                    self.begin_song_preview();
                }
            }
            UiAction::StartSelected => {
                if self.screen != Screen::SongSelect || !self.browser.rows.is_empty() {
                    self.browser.searching = false;
                    self.pending_start.get_or_insert_with(Instant::now);
                }
            }
            UiAction::BackToMenu => {
                self.start_transition();
                self.go_to_main_menu();
            }
            UiAction::PauseResume => self.request_resume(),
            UiAction::PauseRetry => {
                self.paused_time = None;
                self.results = None;
                self.start_transition();
                if let Some(renderer) = &mut self.renderer {
                    renderer.clear_results_atlas();
                }
                self.restart_playback();
            }
            UiAction::ResultsRetry | UiAction::FailRetry => {
                self.start_transition();
                self.restart_playback();
            }
            UiAction::ResultsBack | UiAction::FailBack | UiAction::PauseMainMenu => {
                self.go_to_main_menu();
                self.screen = Screen::SongSelect;
                self.rebuild_ui();
            }
        }
    }

    fn play_sound(&self, sound: Sound) {
        if let Some(sounds) = &self.sounds {
            sounds.play(sound);
        }
    }

    fn set_volume(&mut self, volume: f64) {
        self.settings.volume = volume.clamp(0.0, 1.0);
        audio::set_master_volume(self.settings.volume);
        self.settings.save();
    }

    fn step_volume(&mut self, direction: i32) {
        self.set_volume(song_select::percent_step(self.settings.volume, direction));
        self.volume_toast = Some(Instant::now());
    }

    fn step_effects(&mut self, direction: i32) {
        self.settings.effects_volume = song_select::percent_step(self.settings.effects_volume, direction);
        audio::set_effects_volume(self.settings.effects_volume);
        self.settings.save();
        // Let the new level be heard.
        self.play_sound(Sound::Select);
    }

    /// +1 or -1 if this key changes the music volume. The number pad works too
    /// while the default keys are in use.
    fn volume_direction(&self, code: KeyCode) -> Option<i32> {
        let settings = &self.settings;
        if code == settings.volume_up_key
            || (code == KeyCode::NumpadAdd && settings.volume_up_key == KeyCode::Equal)
        {
            Some(1)
        } else if code == settings.volume_down_key
            || (code == KeyCode::NumpadSubtract && settings.volume_down_key == KeyCode::Minus)
        {
            Some(-1)
        } else {
            None
        }
    }

    /// Keep one player for the chosen song as the screens change, so it is
    /// never restarted just because a menu was opened or closed.
    fn hand_over_song(&mut self) {
        let in_menu = self.screen != Screen::Gameplay || self.viewing_record;
        if self.screen == Screen::SongSelect {
            let Some(menu) = self.audio.take() else {
                return;
            };
            let wanted = self
                .library
                .difficulty(self.selected_pack, self.selected_difficulty)
                .and_then(|difficulty| parse_map_audio_file(&difficulty.osu_path));
            if self.preview_audio.is_none()
                && menu.is_playing()
                && wanted.as_deref() == Some(menu.path())
            {
                self.preview_audio = Some(menu);
                self.preview_pack = Some(self.selected_pack);
                self.preview_difficulty = Some(self.selected_difficulty);
                self.preview_volume = 1.0;
                self.preview_fade_in_started = None;
                self.preview_fade_out_started = None;
            }
        } else if in_menu {
            if let Some(mut preview) = self.preview_audio.take() {
                preview.set_volume(1.0);
                self.audio = Some(preview);
                self.stop_song_preview();
            }
        }
    }

    /// Scroll whichever song-select list is under the pointer.
    fn scroll_list(&mut self, down: bool) {
        let (width, height) = self
            .renderer
            .as_ref()
            .map_or((1366, 768), Renderer::size);
        let scale = (width as f32 / 1366.0).min(height as f32 / 768.0);
        let x = (self.pointer.0 - (width as f32 - 1366.0 * scale) * 0.5) / scale;
        let step = |first: usize, total: usize, rows: usize| {
            let last = total.saturating_sub(rows);
            if down {
                (first + 1).min(last)
            } else {
                first.saturating_sub(1).min(last)
            }
        };
        if x < 720.0 {
            self.browser.first = step(self.browser.first, self.browser.rows.len(), song_select::ROWS);
            self.rebuild_ui();
        } else if !self.browser.chart_view {
            self.record_scroll = step(self.record_scroll, self.map_records.len(), if self.browser.transport { 3 } else { 5 });
        }
    }

    fn choose_wallpaper(&mut self) {
        if let Some(path) = self.pick_picture("Choose a wallpaper") {
            self.set_wallpaper(&path);
        }
    }

    fn pick_picture(&mut self, title: &str) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Pictures", &["png", "jpg", "jpeg"]);
        if let Some(window) = &self.window {
            dialog = dialog.set_parent(window.as_ref());
        }
        let picked = dialog.pick_file();
        // The dialog blocks the game, so that time does not count as idle.
        self.last_input = Instant::now();
        picked
    }

    fn finish_name_input(&mut self) {
        let Some((new, name)) = self.name_input.take() else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if new {
            self.profiles.add(name);
            self.settings.profile = self.profiles.current().id.clone();
            self.settings.save();
        } else {
            self.profiles.rename(name);
        }
        self.rebuild_ui();
    }

    fn step_skin(&mut self, delta: i32) {
        let skins = skin_store::list_skins();
        if skins.is_empty() {
            return;
        }
        let current = self.skin_folder.clone().or_else(default_skin);
        let name = current.as_deref().and_then(Path::file_name);
        let index = skins
            .iter()
            .position(|skin| Some(skin) == current.as_ref())
            .or_else(|| skins.iter().position(|skin| skin.file_name() == name))
            .unwrap_or(0);
        let next = (index as i32 + delta).rem_euclid(skins.len() as i32) as usize;
        self.apply_skin_folder(skins[next].clone());
        self.rebuild_ui();
    }

    fn refresh_records(&mut self) {
        let records = self
            .library
            .difficulty(self.selected_pack, self.selected_difficulty)
            .map(|difficulty| self.profiles.records_for_chart(&difficulty.map_id, difficulty.legacy_map_id.as_deref()))
            .unwrap_or_default();
        self.map_records = records;
        self.record_scroll = 0;
    }

    /// Save a finished or failed manual play to the current account.
    fn record_play(&mut self, failed: bool) {
        if self.mode == PlayMode::Auto || self.watching.is_some() {
            return;
        }
        let Some(map) = self.playing_map_id.clone()
        else {
            return;
        };
        let Some(replay_id) = profiles::new_replay_id() else {
            eprintln!("this play could not be saved: cannot allocate a unique replay ID");
            return;
        };
        let score = ManiaScoreState::from_play_state(&self.play_state);
        let rank = if failed {
            "F".to_owned()
        } else {
            format!("{:?}", score.rank)
        };
        let record = profiles::Record {
            map,
            time: profiles::now(),
            score: score.total_score,
            accuracy: score.accuracy,
            combo: score.highest_combo,
            rank,
            health: self.health.health,
            rate: self.mods.rate,
            failed,
            mods: format!(
                "{} {}",
                self.mods.fail_mods_label(),
                ["", "HR", "STRICT"][usize::from(self.settings.judgement.min(2))]
            )
            .trim()
            .to_owned(),
            label: self.label.clone(),
            creator: self.play_state.beatmap().metadata.creator.clone(),
            counts: score
                .score_result_counts
                .iter()
                .map(|(result, count)| (*result, *count))
                .collect(),
            pauses: Some((self.pause_count, self.paused_seconds)),
            replay_id: Some(replay_id),
        };
        self.shown_pauses = Some(record.pauses);
        let inputs = std::mem::take(&mut self.input_log);
        self.profiles.save_replay(&record, &inputs);
        self.profiles.add_record(record.clone());
        self.last_replay = Some(Replay {
            owner: self.profiles.active,
            record,
            inputs,
        });
    }

    /// Show the results screen of a saved play.
    fn view_record(&mut self, index: usize) {
        let Some((owner, record)) = self.map_records.get(index).cloned() else {
            return;
        };
        self.last_replay = self
            .profiles
            .load_replay(owner, &record)
            .map(|inputs| Replay {
                owner,
                record: record.clone(),
                inputs,
            });
        self.show_record(owner, record);
    }

    /// Replay the play shown on the results screen.
    fn watch_replay(&mut self) {
        let Some(replay) = self.last_replay.clone() else {
            return;
        };
        self.end_watching();
        self.watching = Some(Watching {
            next: 0,
            rate: self.mods.rate,
            mode: self.mode,
            replay,
        });
        if let Some(watching) = &self.watching {
            self.mods.rate = watching.replay.record.rate;
        }
        self.mode = PlayMode::Play;
        self.viewing_record = false;
        self.start_selected_song();
        self.arrived = Some(Instant::now());
    }

    fn end_watching(&mut self) {
        if let Some(watching) = self.watching.take() {
            self.mods.rate = watching.rate;
            self.mode = watching.mode;
        }
    }

    fn show_record(&mut self, owner: usize, record: profiles::Record) {
        self.shown_pauses = Some(record.pauses);
        self.pause_info_open = false;
        let mut score = ManiaScoreState::new(self.play_state.beatmap());
        score.total_score = record.score;
        score.accuracy = record.accuracy;
        score.highest_combo = record.combo;
        score.score_result_counts = record.counts.iter().copied().collect();
        score.rank = [
            ScoreRank::X,
            ScoreRank::S,
            ScoreRank::A,
            ScoreRank::B,
            ScoreRank::C,
            ScoreRank::D,
        ]
        .into_iter()
        .find(|rank| format!("{rank:?}") == record.rank)
        .unwrap_or(ScoreRank::F);
        let assets = self.load_results_images((!record.failed).then_some(score.rank));
        self.background_path = self
            .library
            .difficulty(self.selected_pack, self.selected_difficulty)
            .and_then(|difficulty| difficulty.background_path.clone());
        self.results = Some(ResultsData {
            failed: record.failed,
            score,
            health: record.health,
            rate: record.rate,
            fail_mods: record.mods,
            label: record.label,
            creator: record.creator,
            auto: false,
            player: self.profiles.list[owner].name.clone(),
            assets,
        });
        self.viewing_record = true;
        self.failed = false;
        self.failed_time = None;
        self.paused_time = None;
        self.clock_start = None;
        self.intro_started_at = None;
        self.screen = Screen::Gameplay;
        self.results_shown = Some(Instant::now());
        self.rebuild_ui();
    }

    fn close_record(&mut self) {
        self.viewing_record = false;
        self.results = None;
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }
        self.screen = Screen::SongSelect;
        self.start_transition();
        let scroll = self.record_scroll;
        self.rebuild_ui();
        self.record_scroll = scroll;
    }

    fn load_results_images(
        &mut self,
        rank: Option<ScoreRank>,
    ) -> Option<results::ResultsAssets> {
        let folder = self.skin_folder.clone().or_else(default_skin)?;
        match results::load_results_assets(&folder, rank) {
            Ok(loaded) => {
                let renderer = self.renderer.as_mut()?;
                match renderer.set_results_atlas(loaded.atlas) {
                    Ok(()) => Some(loaded.images),
                    Err(error) => {
                        eprintln!("failed to upload stable results atlas: {error:#}");
                        None
                    }
                }
            }
            Err(error) => {
                eprintln!("stable results assets unavailable, using text results screen: {error:#}");
                None
            }
        }
    }

    /// Copy the picture into the data folder so it survives being moved.
    fn set_wallpaper(&mut self, source: &Path) {
        if let Err(error) = image::open(source) {
            eprintln!("cannot use {} as wallpaper: {error}", source.display());
            return;
        }
        let extension = source
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let stored = storage::data_root()
            .map(|root| root.join(format!("wallpaper.{extension}")))
            .filter(|target| target == source || fs::copy(source, target).is_ok());
        self.settings.wallpaper = Some(stored.unwrap_or_else(|| source.to_path_buf()));
        self.settings.save();
        self.rebuild_ui();
    }

    /// Note user activity. Returns true if it only dismissed the screensaver.
    fn wake(&mut self) -> bool {
        self.last_input = Instant::now();
        if self.screensaver.take().is_none() {
            return false;
        }
        self.woke_at = Some(Instant::now());
        self.idle_delay = screensaver::random_delay();
        true
    }

    fn update_screensaver(&mut self) {
        let eligible = matches!(self.screen, Screen::MainMenu | Screen::SongSelect)
            && self.pending_start.is_none()
            && !self.updater.busy();
        if !eligible {
            self.screensaver = None;
            self.last_input = Instant::now();
        } else if self.screensaver.is_none() && self.last_input.elapsed() >= self.idle_delay {
            self.screensaver = Some(Screensaver::new(600.0, 31.0));
            self.ui_hotspots.clear();
        }
    }

    fn click_at(&mut self, x: f32, y: f32, event_loop: &ActiveEventLoop) {
        if self.capturing_key.is_some() {
            self.capturing_key = None;
            self.keybind_notice = None;
            self.rebuild_ui();
            return;
        }
        let Some(action) = self
            .ui_hotspots
            .iter()
            .rev()
            .find(|hotspot| hotspot.contains(x, y))
            .map(|hotspot| hotspot.action)
        else {
            self.browser.searching = false;
            eprintln!("click at ({x:.0}, {y:.0}) had no hotspot");
            return;
        };
        if action != UiAction::FocusSongSearch { self.browser.searching = false; }
        if let UiAction::SeekSongPercent(percent) = action {
            self.begin_browser_scrub(percent);
            return;
        }
        self.finish_browser_scrub();
        self.handle_ui_action(action, event_loop);
    }

    fn update_title(&self) {
        let Some(window) = &self.window else {
            return;
        };

        let (width, height) = self
            .renderer
            .as_ref()
            .map(Renderer::size)
            .unwrap_or((self.config.resolution.0, self.config.resolution.1));
        let score = &self.hud_score;
        let status = if let Some(results) = &self.results {
            if results.failed {
                "FAILED"
            } else {
                "RESULTS"
            }
        } else if self.screen == Screen::MainMenu {
            "MENU"
        } else if self.screen == Screen::SongSelect {
            "SONG SELECT"
        } else if self.screen == Screen::Settings {
            "SETTINGS"
        } else if self.screen == Screen::LibrarySettings {
            "BEATMAP LIBRARY"
        } else if self.screen == Screen::KeyBinds {
            "KEY BINDS"
        } else if self.screen == Screen::ModeSelect {
            "MODE / SPEED"
        } else if self.screen == Screen::Profiles {
            "ACCOUNTS"
        } else if self.screen == Screen::SkinPrompt {
            "ADD SKIN"
        } else if self.failed {
            "FAILED"
        } else if self.paused_time.is_some() {
            "PAUSED"
        } else {
            self.mode.label()
        };
        let hp = format!("HP {:.1}%", self.health.health * 100.0);
        let fail_mods = self.mods.fail_mods_label();
        let fail_mods = if fail_mods.is_empty() {
            String::new()
        } else {
            format!(" | {fail_mods}")
        };

        window.set_title(&format!(
            "OZtapM 1.0 ALPHA | {:.0} FPS | {}x{} | scroll {:.1} | rate {:.2}x{} | {} | {} ({:.2}%) x{} | {} | {}",
            self.fps,
            width,
            height,
            self.scroll_speed,
            self.mods.rate,
            fail_mods,
            status,
            score.total_score,
            score.accuracy * 100.0,
            score.combo,
            hp,
            self.label
        ));
    }

    fn cycle_resolution(&mut self) {
        self.step_resolution(1);
    }

    fn step_resolution(&mut self, delta: i32) {
        let index = RESOLUTIONS
            .iter()
            .position(|resolution| *resolution == self.settings.resolution);
        let next = match index {
            Some(index) => {
                (index as i32 + delta).rem_euclid(RESOLUTIONS.len() as i32) as usize
            }
            None if delta > 0 => 0,
            None => RESOLUTIONS.len() - 1,
        };
        self.resolution_index = next;
        self.settings.resolution = RESOLUTIONS[next];
        self.config.resolution = self.settings.resolution;
        self.settings.save();
        if let Some(window) = &self.window {
            if window.fullscreen().is_none() {
                let (width, height) = self.settings.resolution;
                let _ = window.request_inner_size(PhysicalSize::new(width, height));
            }
        }
        self.update_title();
    }

    fn step_fps_cap(&mut self, delta: i32) {
        let index = FPS_CAPS
            .iter()
            .position(|limit| *limit == self.settings.fps_cap);
        let next = match index {
            Some(index) => {
                (index as i32 + delta).rem_euclid(FPS_CAPS.len() as i32) as usize
            }
            None if delta > 0 => 0,
            None => FPS_CAPS.len() - 1,
        };
        self.settings.fps_cap = FPS_CAPS[next];
        if self.settings.fps_cap == 0 {
            // Unlimited uses the unlocked immediate present mode; VSync and
            // mailbox are pacing choices for a capped mode.
            self.settings.pacing = PacingMode::LowLatency;
        }
        self.last_frame = Some(Instant::now());
        self.sync_present_mode();
        self.settings.save();
        self.update_title();
    }

    fn step_pacing(&mut self, delta: i32) {
        if self.settings.fps_cap == 0 {
            // Choosing VSync or Mailbox from uncapped mode needs a cap to pace
            // against; start at the default cap rather than ignoring the user.
            self.settings.fps_cap = DEFAULT_FPS_CAP;
        }
        self.settings.pacing = if delta >= 0 {
            self.settings.pacing.next()
        } else {
            self.settings.pacing.previous()
        };
        self.last_frame = Some(Instant::now());
        self.sync_present_mode();
        self.settings.save();
        self.update_title();
    }

    fn step_menu_fps_cap(&mut self, delta: i32) {
        let index = MENU_FPS_CAPS
            .iter()
            .position(|limit| *limit == self.settings.menu_fps_cap);
        let next = match index {
            Some(index) => {
                (index as i32 + delta).rem_euclid(MENU_FPS_CAPS.len() as i32) as usize
            }
            None if delta > 0 => 0,
            None => MENU_FPS_CAPS.len() - 1,
        };
        self.settings.menu_fps_cap = MENU_FPS_CAPS[next];
        self.last_frame = Some(Instant::now());
        self.settings.save();
        self.update_title();
    }

    fn sync_present_mode(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            if let Err(error) = renderer.set_pacing(
                self.settings.pacing,
                self.settings.fps_cap == 0,
            ) {
                eprintln!("could not switch present mode: {error:#}");
            }
        }
    }

    fn idle_screen(&self) -> bool {
        // Animations run at the full frame rate, not the menu cap.
        let recent = |t: Instant| t.elapsed().as_secs_f32() < 0.7;
        if self.screen_transition.map_or(false, |(t, _)| recent(t))
            || self.pending_start.is_some()
            || self.screensaver.is_some()
            || self.volume_toast.map_or(false, |shown| shown.elapsed().as_secs_f32() < 1.7)
            || self.woke_at.map_or(false, recent)
            || self.chart_ended.is_some()
            || self.leaving_results.is_some()
            || self.arrived.map_or(false, recent)
            || self.results_shown.map_or(false, recent)
            || self.resume_started.is_some()
            || self.intro_started_at.map_or(false, recent)
            || (self.paused_time.is_some() && recent(self.paused_at))
        {
            return false;
        }
        self.screen != Screen::Gameplay
            || self.paused_time.is_some()
            || self.results.is_some()
    }

    fn toggle_fullscreen(&mut self) {
        let Some(window) = &self.window else {
            return;
        };

        let fullscreen = window.fullscreen().is_none();
        self.settings.fullscreen = fullscreen;
        self.config.fullscreen = fullscreen;
        set_fullscreen_marker(fullscreen);
        if fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else {
            window.set_fullscreen(None);
            let (width, height) = self.settings.resolution;
            let _ = window.request_inner_size(PhysicalSize::new(width, height));
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.fullscreen = fullscreen;
        }
        self.sync_present_mode();
        self.settings.save();
        self.update_title();
    }

    fn change_scroll_speed(&mut self, delta: f64) {
        self.scroll_speed = (self.scroll_speed + delta).clamp(MIN_SCROLL_SPEED, MAX_SCROLL_SPEED);
        self.settings.scroll_speed = self.scroll_speed;
        self.settings.save();
        self.update_title();
    }

    fn change_rate(&mut self, delta: f64) {
        let new_rate = (self.mods.rate + delta).clamp(MIN_RATE, MAX_RATE);
        if (new_rate - self.mods.rate).abs() < 1e-9 {
            return;
        }

        // Preserve the current map time when the rate changes mid-play instead
        // of letting the entire elapsed time be scaled retroactively.
        if let Some(clock_start) = self.clock_start {
            self.clock_map_offset += clock_start.elapsed().as_secs_f64() * 1000.0 * self.mods.rate;
            self.clock_start = Some(Instant::now());
        }

        self.mods.rate = new_rate;
        let current_time = self.current_time();
        // Only live gameplay needs restarting; pause and intro start it later.
        if self.screen == Screen::Gameplay
            && self.paused_time.is_none()
            && self.intro_started_at.is_none()
        {
            if let Some(audio) = &mut self.audio {
                if let Err(error) = audio.start(current_time, new_rate) {
                    eprintln!("audio restart failed: {error:#}");
                }
            }
        }
        self.settings.rate = new_rate;
        self.config.mods.rate = new_rate;
        self.settings.save();
        self.update_title();
    }

    fn show_results(&mut self, failed: bool) {
        self.write_performance_log();
        if self.results.is_some() {
            return;
        }
        // A finished replay shows the saved result, not a recalculated one.
        if !failed {
            if let Some(watching) = &self.watching {
                let (owner, record) = (watching.replay.owner, watching.replay.record.clone());
                self.last_replay = Some(watching.replay.clone());
                self.end_watching();
                self.show_record(owner, record);
                return;
            }
        }

        self.health = ManiaHealthState::from_play_state_with_mods(&self.play_state, self.mods);
        let failed = failed || self.health.has_failed;
        self.failed = failed;
        let score = ManiaScoreState::from_play_state(&self.play_state);

        let assets = self.load_results_images((!failed).then_some(score.rank));
        self.record_play(failed);

        self.results = Some(ResultsData {
            failed,
            score,
            health: self.health.health,
            rate: self.mods.rate,
            fail_mods: self.mods.fail_mods_label(),
            label: self.label.clone(),
            creator: self.play_state.beatmap().metadata.creator.clone(),
            auto: self.mode == PlayMode::Auto,
            player: self.profiles.current().name.clone(),
            assets,
        });

        self.paused_time = None;
        self.chart_ended = None;
        self.results_shown = Some(Instant::now());
        // A cleared song keeps playing behind the results until it ends.
        if failed {
            if let Some(audio) = &mut self.audio {
                audio.stop();
            }
        }
        self.update_title();
    }

    fn show_failure(&mut self, real_time: f64) {
        if let Some(watching) = &self.watching {
            self.last_replay = Some(watching.replay.clone());
            self.shown_pauses = Some(watching.replay.record.pauses);
        }
        self.write_performance_log();
        self.record_play(true);
        self.results = None;
        self.failed = true;
        self.failed_time = Some(real_time);
        self.chart_ended = None;
        self.paused_time = None;
        self.intro_started_at = None;
        if let Some(audio) = &mut self.audio {
            audio.stop();
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }
        self.update_title();
    }

    fn restart_playback(&mut self) {
        self.menu_theme.suspend();
        self.selected_song_since_boot = true;
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }

        let beatmap = self.play_state.beatmap().clone();
        let column_count = beatmap.total_columns().max(1) as usize;
        self.play_state = ManiaPlayState::new(beatmap);
        // A replay is judged the way it was played.
        let judgement = match &self.watching {
            Some(watching) if watching.replay.record.mods.contains("STRICT") => 2,
            Some(watching) if watching.replay.record.mods.contains("HR") => 1,
            Some(_) => 0,
            None => self.settings.judgement,
        };
        self.input_log.clear();
        self.pause_count = 0;
        self.paused_seconds = 0.0;
        self.shown_pauses = None;
        self.pause_info_open = false;
        self.last_replay = None;
        if let Some(watching) = &mut self.watching {
            watching.next = 0;
        }
        match judgement {
            1 => self.play_state.set_strictness(1.4, 1.5),
            2 => self.play_state.set_strictness(1.4, 1.0),
            _ => {}
        }
        self.health = ManiaHealthState::new_with_mods(self.play_state.beatmap(), self.mods);
        self.health_sequence = 0;
        self.hud_score = ManiaScoreState::new(self.play_state.beatmap());
        self.hud_sequence = 0;
        self.hud_last_update = Instant::now();
        self.combo_change_time = None;
        self.judgement = None;
        self.results = None;
        self.chart_ended = None;
        self.leaving_results = None;
        self.failed = false;
        self.failed_time = None;
        self.paused_time = None;
        self.health_last_update = Instant::now();
        self.auto_frame_index = 0;
        self.auto_pressed.clear();
        self.manual_pressed = vec![false; column_count];
        self.clock_map_offset = 0.0;
        self.intro_started_at = Some(Instant::now());
        self.resume_started = None;
        self.clock_start = None;
        if let Some(audio) = &mut self.audio {
            audio.stop();
        }
        self.fps_frames = 0;
        self.fps_last_update = Instant::now();
        self.update_title();
    }

    fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            PlayMode::Auto => PlayMode::Play,
            PlayMode::Play => PlayMode::Auto,
        };
        self.settings.auto_play = self.mode == PlayMode::Auto;
        self.config.auto = self.settings.auto_play;
        self.settings.save();
        self.restart_playback();
        println!(
            "mode: {} (restarted; map time {:.0} ms)",
            self.mode.label(),
            self.song_start
        );
    }

    fn set_play_mode(&mut self, auto_play: bool) {
        self.mode = if auto_play {
            PlayMode::Auto
        } else {
            PlayMode::Play
        };
        self.settings.auto_play = auto_play;
        self.config.auto = auto_play;
        self.settings.save();
        self.update_title();
    }

    fn adjust_background_brightness(&mut self, delta: f64) {
        let brightness = ((self.settings.background_brightness + delta) * 100.0).round().clamp(0.0, 100.0) / 100.0;
        if (brightness - self.settings.background_brightness).abs() < 1e-9 {
            return;
        }
        self.settings.background_brightness = brightness;
        self.settings.save();
    }

    fn step_play_rate(&mut self, delta: i32) {
        let index = RATE_PRESETS
            .iter()
            .position(|rate| (rate - self.mods.rate).abs() < 0.001);
        let next = match index {
            Some(index) => {
                (index as i32 + delta).rem_euclid(RATE_PRESETS.len() as i32) as usize
            }
            None if delta > 0 => 0,
            None => RATE_PRESETS.len() - 1,
        };
        self.set_exact_rate(RATE_PRESETS[next]);
    }

    fn set_exact_rate(&mut self, rate: f64) {
        self.mods.rate = rate;
        self.settings.rate = rate;
        self.config.mods.rate = rate;
        self.settings.save();
        self.update_title();
    }

    fn manual_column_for_key(&self, key: KeyCode) -> Option<usize> {
        self.settings
            .manual_keys(self.play_state.beatmap().total_columns())?
            .iter()
            .position(|mapped| *mapped == key)
    }

    fn advance_playback(&mut self, current_time: f64) {
        match self.mode {
            PlayMode::Auto => {
                while self.auto_frame_index < self.replay.frames.len() {
                    let frame = self.replay.frames[self.auto_frame_index].clone();

                    if frame.time > current_time {
                        break;
                    }

                    self.play_state.update(frame.time);

                    let previous = self.auto_pressed.clone();

                    for &column in &previous {
                        if !frame.actions.contains(&column) {
                            self.play_state.release(column, frame.time);
                        }
                    }

                    for &column in &frame.actions {
                        if !previous.contains(&column) {
                            self.play_state.press(column, frame.time);
                        }
                    }

                    self.auto_pressed = frame.actions;
                    self.play_state.update(frame.time);
                    self.auto_frame_index += 1;
                }

                self.play_state.update(current_time);
            }
            PlayMode::Play => {
                if let Some(watching) = &mut self.watching {
                    while let Some(&input) = watching.replay.inputs.get(watching.next) {
                        if input.time > current_time {
                            break;
                        }
                        watching.next += 1;
                        if let Some(held) = usize::try_from(input.column)
                            .ok()
                            .and_then(|column| self.manual_pressed.get_mut(column))
                        {
                            *held = input.pressed;
                        }
                        self.play_state.update(input.time);
                        if input.pressed {
                            self.play_state.press(input.column, input.time);
                        } else {
                            self.play_state.release(input.column, input.time);
                        }
                    }
                }
                self.play_state.update(current_time);
            }
        }
    }

    fn pressed_columns(&self) -> Vec<i32> {
        match self.mode {
            PlayMode::Auto => self.auto_pressed.clone(),
            PlayMode::Play => self
                .manual_pressed
                .iter()
                .enumerate()
                .filter_map(|(column, pressed)| (*pressed).then_some(column as i32))
                .collect(),
        }
    }

    fn start_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title("OZtapM 1.0 ALPHA")
            .with_window_icon(load_window_icon())
            .with_inner_size(PhysicalSize::new(
                self.config.resolution.0,
                self.config.resolution.1,
            ))
            .with_min_inner_size(PhysicalSize::new(640, 360));

        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                eprintln!("failed to create window: {error}");
                event_loop.exit();
                return;
            }
        };

        let renderer = match Renderer::new(
            window.clone(),
            self.pending_skin_atlas.take(),
            self.settings.pacing,
            self.settings.fps_cap == 0,
        ) {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!("failed to initialize renderer: {error:#}");
                event_loop.exit();
                return;
            }
        };

        if self.config.fullscreen {
            set_fullscreen_marker(true);
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }

        self.window = Some(window);
        self.start_transition();
        self.renderer = Some(renderer);
        if let Some(renderer) = &mut self.renderer {
            renderer.fullscreen = self.config.fullscreen;
        }
        self.sync_present_mode();
        self.rebuild_ui();
        if self.screen == Screen::Gameplay {
            self.restart_playback();
        }

        println!("OZtapM Rust");
        if let Some(root) = storage::data_root() {
            println!("data: {}", root.display());
        }
        println!("map: {}", self.label);
        println!(
            "resolution: {}x{}, scroll speed: {:.1}, rate: {:.2}x, mods: [{}], mode: {}, frame caps: gameplay {}, menu {}, pacing {}",
            self.config.resolution.0,
            self.config.resolution.1,
            self.scroll_speed,
            self.mods.rate,
            self.mods.fail_mods_label(),
            self.mode.label(),
            if self.settings.fps_cap == 0 {
                "unlimited".to_owned()
            } else {
                format!("{} FPS", self.settings.fps_cap)
            },
            if self.settings.menu_fps_cap == 0 {
                "off".to_owned()
            } else {
                format!("{} FPS", self.settings.menu_fps_cap)
            },
            self.settings.pacing.label()
        );
        println!("controls: M mode/speed, S settings (menu), Esc pause/back, F1 resolution, F11 fullscreen, [ / ] scroll speed, Tab Auto/Play");

        if self.mode == PlayMode::Play {
            if let Some(keys) = manual_keys(self.play_state.beatmap().total_columns()) {
                println!("manual keys: {:?}", keys);
            } else {
                println!(
                    "manual input is only mapped for 4K-8K; this map has {} columns",
                    self.play_state.beatmap().total_columns()
                );
            }
        }
    }

    /// Append how smoothly the last song ran to `performance.txt`.
    fn write_performance_log(&mut self) {
        let stats = std::mem::take(&mut self.frame_stats);
        if stats.frames == 0 {
            return;
        }
        let Some(path) = storage::data_root().map(|root| root.join("performance.txt")) else {
            return;
        };
        let graphics = self
            .renderer
            .as_ref()
            .map(|renderer| renderer.description())
            .unwrap_or_default();
        let line = format!(
            "{} | average {:.0} FPS | worst gap {:.0} ms | gaps over 50 ms: {} of {} | worst input wait {} ms | filter keys {} | {graphics}\n",
            self.label,
            f64::from(stats.frames) / stats.seconds.max(0.001),
            stats.worst * 1000.0,
            stats.slow,
            stats.frames,
            std::mem::take(&mut self.input_test.worst_delay),
            if input_test::filter_keys_on() { "ON" } else { "off" },
        );
        let written = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
        if let Err(error) = written {
            eprintln!("failed to write the performance log: {error}");
        }
    }

    fn poll_updater(&mut self, event_loop: &ActiveEventLoop) {
        // Keep gameplay uninterrupted if the player leaves the main menu
        // while the background check/download finishes.
        if self.screen != Screen::MainMenu || self.screensaver.is_some() {
            return;
        }
        let Some(event) = self.updater.poll() else { return };
        let notice = |message: &str| {
            rfd::MessageDialog::new()
                .set_title("OZtapM - GitHub update")
                .set_description(message)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
        };
        let confirm = |message: &str| {
            rfd::MessageDialog::new()
                .set_title("OZtapM - GitHub update")
                .set_description(message)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show() == rfd::MessageDialogResult::Yes
        };
        match event {
            updater::UpdateEvent::Checked(Ok(Some(release))) => {
                self.updater.status = format!("{} AVAILABLE", release.tag);
                let message = format!(
                    "GitHub has OZtapM {} (installed {}).\n\nDownload the Windows update from threeveezero/OZtapM-Rust?\n\nYou can keep using the menu while it downloads. Installation and restart require a second confirmation.",
                    release.tag, updater::installed_version()
                );
                if confirm(&message) { self.updater.download(release); }
            }
            updater::UpdateEvent::Checked(Ok(None)) => {
                self.updater.status = "UP TO DATE".into();
                notice(&format!("OZtapM {} is up to date. No newer stable Windows release was found.", updater::installed_version()));
            }
            updater::UpdateEvent::Downloaded(Ok(prepared)) => {
                if confirm("The Windows update is downloaded and validated.\n\nClose OZtapM, install it and restart now?\n\nProfiles, settings, imported maps and imported skins are preserved. Previous game files will be backed up beside the game.\n\nNo discards this download.") {
                    match prepared.launch() {
                        Ok(()) => {
                            self.settings.save();
                            self.updater.status = "RESTARTING...".into();
                            event_loop.exit();
                        }
                        Err(error) => {
                            self.updater.status = "UPDATE FAILED - CLICK TO RETRY".into();
                            notice(&error);
                            prepared.discard();
                        }
                    }
                } else {
                    prepared.discard();
                    self.updater.status = "UPDATE CANCELLED - CLICK TO CHECK".into();
                }
            }
            updater::UpdateEvent::Checked(Err(error))
            | updater::UpdateEvent::Downloaded(Err(error)) => {
                self.updater.status = "UPDATE FAILED - CLICK TO RETRY".into();
                notice(&error);
            }
        }
        self.last_input = Instant::now();
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_updater(event_loop);
        self.poll_content_imports();
        if !matches!(self.screen, Screen::Gameplay | Screen::SkinPrompt)
            && self.pending_start.is_none() && self.leaving_results.is_none()
            && self.external_library.poll() {
            self.merge_song_sources();
            if self.screen == Screen::SongSelect { self.rebuild_ui(); }
        }
        if event_loop.exiting() { return; }
        let playing = self.screen == Screen::Gameplay
            && self.paused_time.is_none()
            && self.results.is_none()
            && !self.failed;
        if let Some(last) = self.last_frame.filter(|_| playing) {
            self.frame_stats.add(last.elapsed().as_secs_f64());
        }
        // Frame pacing is measured from the start of this frame, so rendering
        // time is part of the frame budget rather than added on top of it.
        self.last_frame = Some(Instant::now());
        self.update_song_preview();
        self.update_browser();
        self.update_menu_music();
        self.update_intro();
        self.update_delayed_actions();
        if let Some((since, action)) = self.leaving_results {
            if since.elapsed().as_secs_f32() >= FADE {
                self.handle_ui_action(action, event_loop);
            }
        }
        self.update_screensaver();
        let real_time = self.current_time();

        if self.screen == Screen::Gameplay
            && self.paused_time.is_none()
            && !self.failed
            && self.results.is_none()
            && self.intro_started_at.is_none()
        {
            self.advance_playback(real_time);

            // In-gameplay HUD: combo and the latest hit judgement. The skin
            // editor preview updates these immediately; process new results at
            // 60 Hz so the 220 ms judgement animation is not delayed by the
            // slower 10 Hz health pass.
            if self.hud_last_update.elapsed() >= Duration::from_millis(16) {
                for event in self.play_state.result_events_since(self.hud_sequence) {
                    self.hud_score.apply_event(event);
                    self.hud_sequence = self.hud_sequence.max(event.sequence);

                    if event.result.increases_combo() {
                        self.combo_change_time = Some(event.raw_time);
                    }

                    if matches!(
                        event.part,
                        ManiaResultPart::Note | ManiaResultPart::HoldHead | ManiaResultPart::HoldTail
                    ) && matches!(
                        event.result,
                        HitResult::Perfect
                            | HitResult::Great
                            | HitResult::Good
                            | HitResult::Ok
                            | HitResult::Meh
                            | HitResult::Miss
                    ) {
                        self.judgement = Some(JudgementVisual {
                            result: event.result,
                            time: event.raw_time,
                        });
                    }
                }
                self.hud_last_update = Instant::now();
            }

            // Health is recomputed from the applied results at 10 Hz. This is
            // much cheaper than scanning every note on every frame while still
            // stopping the play state promptly when health reaches zero.
            if self.health_last_update.elapsed() >= Duration::from_millis(100) {
                for event in self.play_state.result_events_since(self.health_sequence) {
                    self.health.apply_event(event);
                    self.health_sequence = self.health_sequence.max(event.sequence);
                }
                self.health_last_update = Instant::now();

                // A replay of a cleared play never fails.
                let cleared_replay = self
                    .watching
                    .as_ref()
                    .is_some_and(|watching| !watching.replay.record.failed);
                if self.health.has_failed && !cleared_replay {
                    println!(
                        "failed at {:.0} ms (health {:.4})",
                        real_time, self.health.health
                    );
                    self.show_failure(real_time);
                }
            }

            if self.results.is_none()
                && !self.failed
                && !self.play_state.objects().is_empty()
                && self.play_state.all_objects_judged()
            {
                // Let the last judgement show and the screen fade out. The
                // results then freeze the chart while the music carries on.
                let ended = *self.chart_ended.get_or_insert_with(Instant::now);
                if ended.elapsed().as_secs_f32() >= 1.1 {
                    self.failed_time = Some(real_time);
                    self.show_results(false);
                }
            }
        }

        let current_time = self.failed_time.unwrap_or(real_time);
        let pressed = if self.failed || self.results.is_some() {
            Vec::new()
        } else {
            self.pressed_columns()
        };

        let (width, height) = match &self.renderer {
            Some(renderer) => renderer.size(),
            None => return,
        };
        let song_position = self.browser_position();
        if self.screen == Screen::SongSelect {
            let scale = (width as f32 / 1366.0).min(height as f32 / 768.0);
            let x = (self.pointer.0 - (width as f32 - 1366.0 * scale) * 0.5) / scale;
            let y = (self.pointer.1 - (height as f32 - 768.0 * scale) * 0.5) / scale;
            let hover = self.browser.rows.iter().skip(self.browser.first).take(song_select::ROWS).enumerate()
                .find(|(row, pick)| {
                    let top = 94.0 + *row as f32 * 136.0;
                    x >= 40.0 && x <= 576.0 + 104.0 * self.browser.expansion(**pick) && y >= top && y <= top + 108.0
                }).map(|(_, pick)| *pick);
            self.browser.set_hover(hover);
        }
        let results_scene = self.results.as_ref().filter(|_| !self.failed).map(|results| {
            results::build_results_scene(results, width as f32, height as f32)
        });
        let results_background = self.ui_assets.as_ref().map(|assets| {
            ui::build_gameplay_background(
                assets,
                self.settings.background_brightness,
                width as f32,
                height as f32,
            )
        });
        let on_result = self.results.is_some() || self.failed;
        let replay_button = self.ui_assets.as_ref().filter(|_| on_result).map(|assets| {
            let (w, h) = (width as f32, height as f32);
            let mut frame = if self.last_replay.is_some() {
                ui::build_replay_button(assets, w, h)
            } else {
                ui::UiFrame {
                    scene: scene::Scene {
                        colored: Vec::new(),
                        textured: Vec::new(),
                    },
                    hotspots: Vec::new(),
                }
            };
            if let Some(pauses) = self.shown_pauses {
                ui::add_pause_info(&mut frame, assets, pauses, self.pause_info_open, w, h);
            }
            frame
        });
        let mut hotspots = Vec::new();
        let intro_remaining_before_render = self.intro_remaining();
        let fade_blackout = match (self.pending_start, self.intro_started_at) {
            (Some(t), _) => Some((t.elapsed().as_secs_f32() / 0.3).min(1.0)),
            (None, Some(t)) if t.elapsed().as_secs_f32() < 0.6 => {
                Some(1.0 - t.elapsed().as_secs_f32() / 0.6)
            }
            _ => self.transition_blackout(),
        };
        let results_fade = if let Some((since, _)) = self.leaving_results {
            Some((since.elapsed().as_secs_f32() / FADE).min(1.0))
        } else if let Some(ended) = self.chart_ended {
            Some(((ended.elapsed().as_secs_f32() - 0.6) / 0.5).clamp(0.0, 1.0))
        } else {
            self.results_shown
                .filter(|_| self.results.is_some())
                .map(|shown| 1.0 - shown.elapsed().as_secs_f32() / 0.5)
                .filter(|alpha| *alpha > 0.0)
        };
        let arriving = self
            .arrived
            .map(|since| 1.0 - since.elapsed().as_secs_f32() / FADE)
            .filter(|alpha| *alpha > 0.0);
        let starting = self
            .pending_start
            .map(|since| (since.elapsed().as_secs_f32() / 0.3).min(1.0));
        let fade_blackout = results_fade.or(starting).or(arriving).or(fade_blackout);
        let foreground_alpha = 1.0 - fade_blackout.unwrap_or(0.0).clamp(0.0, 1.0);
        let preview_ready = self.screen == Screen::SongSelect && self.browser.chart_view
            && self.browser.detail.is_some() && self.preview_skin.is_some() && !self.browser.rows.is_empty();
        self.browser.preview_fade.target(if preview_ready { 1.0 } else { 0.0 }, 0.35, Instant::now());
        let preview_opacity = self.browser.preview_opacity();
        let chart_preview = if self.screen == Screen::SongSelect && preview_opacity > 0.0
            && !self.browser.rows.is_empty() {
            self.browser.detail.as_ref().zip(self.preview_skin.as_ref())
                .filter(|(detail, _)| self.library.difficulty(self.selected_pack, self.selected_difficulty)
                    .is_some_and(|map| map.map_id == detail.id))
                .map(|(detail, skin)| {
                    let mut preview = scene::build_chart_preview(detail, song_position, self.settings.scroll_speed / self.mods.rate,
                        self.settings.upscroll, skin, self.browser.transport, width as f32, height as f32);
                    ui::fade_scene(&mut preview, foreground_alpha * preview_opacity);
                    preview
                })
        } else { None };

        let Some(renderer) = &mut self.renderer else {
            return;
        };
        // Fade foreground layers, never blacken the persistent wallpaper when
        // navigating menus or entering a chart. Results retain their own fade.
        renderer.fade = if self.results.is_some() || self.failed { fade_blackout.unwrap_or(0.0) } else { 0.0 };

        let render_result = if self.results.is_some() {
            // Failure is handled by the separate failed screen; a successful
            // result keeps the beatmap background behind the results panel.
            match &results_scene {
                Some(scene) => {
                    let (w, h) = renderer.size();
                    let k = (w as f32 / 1366.0).min(h as f32 / 768.0);
                    let (ox, oy) = ((w as f32 - 1366.0 * k) * 0.5, (h as f32 - 768.0 * k) * 0.5);
                    let area = |action, x: f32, y: f32, width: f32, height: f32| ui::Hotspot {
                        action,
                        x: ox + x * k,
                        y: oy + y * k,
                        width: width * k,
                        height: height * k,
                    };
                    hotspots = vec![
                        area(UiAction::ResultsRetry, 1148.0, 478.0, 122.0, 46.0),
                        area(UiAction::ResultsBack, 8.0, 694.0, 176.0, 60.0),
                    ];
                    if let Some(button) = &replay_button {
                        hotspots.extend(button.hotspots.iter().cloned());
                    }
                    renderer.render_layered(
                        results_background.as_ref(),
                        Some(scene),
                        replay_button.as_ref().map(|button| &button.scene),
                    )
                }
                None => renderer.render_layered(None, None, None),
            }
        } else if self.failed {
            if let Some(assets) = &self.ui_assets {
                let frame = ui::build_fail_screen(
                    assets,
                    &self.label,
                    width as f32,
                    height as f32,
                );
                hotspots = frame.hotspots.clone();
                if let Some(button) = &replay_button {
                    hotspots.extend(button.hotspots.iter().cloned());
                }
                renderer.render_layered(
                    Some(&frame.scene),
                    None,
                    replay_button.as_ref().map(|button| &button.scene),
                )
            } else {
                renderer.render_layered(None, None, None)
            }
        } else if self.screen != Screen::Gameplay {
            if let Some(assets) = &self.ui_assets {
                let frame = match self.screen {
                    Screen::MainMenu => {
                        let mut frame = ui::build_main_menu(
                            assets,
                            &self.library,
                            self.mode == PlayMode::Auto,
                            self.mods.rate,
                            width as f32,
                            height as f32,
                        );
                        ui::add_main_menu_profile(
                            &mut frame,
                            assets,
                            &self.profiles,
                            width as f32,
                            height as f32,
                        );
                        ui::add_update_button(
                            &mut frame,
                            assets,
                            &self.updater.status,
                            self.updater.busy(),
                            width as f32,
                            height as f32,
                        );
                        frame
                    }
                    Screen::SongSelect => {
                        let (w, h) = (width as f32, height as f32);
                        let mut frame = ui::build_song_browser(assets, &self.library, &self.browser,
                            (self.selected_pack, self.selected_difficulty), song_position, self.settings.volume, w, h);
                        if preview_opacity < 1.0 && !self.browser.rows.is_empty() {
                            let start = frame.scene.textured.len();
                            let hits = frame.hotspots.len();
                            ui::add_browser_records(
                                &mut frame,
                                assets,
                                &self.profiles,
                                &self.map_records,
                                self.record_scroll,
                                self.browser.transport,
                                w,
                                h,
                            );
                            for vertex in &mut frame.scene.textured[start..] { vertex.color[3] *= 1.0 - preview_opacity; }
                            if self.browser.chart_view { frame.hotspots.truncate(hits); }
                        }
                        ui::add_browser_profile(&mut frame, assets, &self.profiles, w, h);
                        frame
                    }
                    Screen::Settings => {
                        let (w, h) = (width as f32, height as f32);
                        let mut frame = ui::build_settings(assets, &self.settings, w, h);
                        let skin = self.skin_folder.clone().or_else(default_skin);
                        let name = skin
                            .as_deref()
                            .and_then(Path::file_name)
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        ui::add_skin_picker(&mut frame, assets, &name, w, h);
                        ui::add_volume_controls(
                            &mut frame,
                            assets,
                            &self.settings,
                            self.capturing_volume,
                            w,
                            h,
                        );
                        frame
                    }
                    Screen::Profiles => ui::build_profiles(
                        assets,
                        &self.profiles,
                        self.name_input.as_ref().map(|(_, name)| name.as_str()),
                        width as f32,
                        height as f32,
                    ),
                    Screen::LibrarySettings => ui::build_library_settings(
                        assets, self.settings.osu_songs.as_deref(), &self.external_library.status,
                        self.external_library.progress.as_ref(),
                        self.profiles.can_save(), width as f32, height as f32,
                    ),
                    Screen::KeyBinds => ui::build_keybinds(
                        assets,
                        &self.settings,
                        self.capturing_key,
                        self.keybind_notice.as_deref(),
                        width as f32,
                        height as f32,
                    ),
                    Screen::ModeSelect => {
                        let mut frame = ui::build_mode_select(
                        assets,
                        self.mode == PlayMode::Auto,
                        self.mods.rate,
                        width as f32,
                        height as f32,
                    );
                        ui::add_judgement_button(
                            &mut frame,
                            assets,
                            self.settings.judgement,
                            width as f32,
                            height as f32,
                        );
                        frame
                    }
                    Screen::SkinPrompt => {
                        let name = self
                            .pending_skin
                            .as_ref()
                            .and_then(|path| path.file_stem())
                            .and_then(|name| name.to_str())
                            .unwrap_or("skin");
                        ui::build_skin_prompt(assets, name, width as f32, height as f32)
                    }
                    Screen::Gameplay => unreachable!(),
                };
                hotspots = frame.hotspots;
                let mut scene = frame.scene;
                if self.screen != Screen::SongSelect {
                    // Existing menu builders begin with wallpaper + dim quad.
                    // Those are now rendered separately, without transition alpha.
                    scene.textured.drain(..12.min(scene.textured.len()));
                }
                ui::fade_scene(&mut scene, foreground_alpha);
                if self
                    .volume_toast
                    .is_some_and(|shown| shown.elapsed().as_secs_f32() < 1.5)
                {
                    let toast = ui::build_volume_toast(
                        assets,
                        self.settings.volume,
                        width as f32,
                        height as f32,
                    );
                    scene.textured.extend(toast.textured);
                }
                if self.input_test.visible {
                    let panel = ui::build_input_test(
                        assets,
                        &self.input_test.lines(self.fps),
                        width as f32,
                        height as f32,
                    );
                    scene.textured.extend(panel.textured);
                }
                if let Some(saver) = &mut self.screensaver {
                    // Wallpaper underneath, the menu fading out, then the logo.
                    let background = ui::build_gameplay_background(
                        assets,
                        0.6,
                        width as f32,
                        height as f32,
                    );
                    let alpha = saver.menu_alpha();
                    for vertex in &mut scene.textured {
                        vertex.color[3] *= alpha;
                    }
                    let logo =
                        ui::build_bouncing_logo(assets, saver, width as f32, height as f32);
                    scene.textured.extend(logo.textured);
                    hotspots.clear();
                    renderer.render_layered(Some(&background), None, Some(&scene))
                } else {
                    let since_wake = self.woke_at.map_or(1.0, |t| t.elapsed().as_secs_f32() / 0.35);
                    if since_wake < 1.0 {
                        let background = ui::build_gameplay_background(
                            assets,
                            0.6,
                            width as f32,
                            height as f32,
                        );
                        for vertex in &mut scene.textured {
                            vertex.color[3] *= since_wake;
                        }
                        renderer.render_layered(Some(&background), None, Some(&scene))
                    } else {
                        let background = ui::build_gameplay_background(assets,
                            if self.screen == Screen::SongSelect { self.settings.background_brightness } else { 0.6 },
                            width as f32, height as f32);
                        if let Some(preview) = &chart_preview {
                            renderer.render_menu_preview(&background, &scene, preview)
                        } else { renderer.render_layered(Some(&background), None, Some(&scene)) }
                    }
                }
            } else {
                renderer.render_layered(None, None, None)
            }
        } else {
            // Before the song starts the clock counts up towards song_start.
            let scene_time = match intro_remaining_before_render {
                Some(left) if self.intro_started_at.is_some() => {
                    self.song_start - left * self.mods.rate
                }
                _ => current_time,
            };
            let length = self
                .library
                .packs
                .get(self.selected_pack)
                .and_then(|pack| pack.difficulties.get(self.selected_difficulty))
                .map_or(0.0, |difficulty| difficulty.length_ms as f64);
            let input = SceneInput {
                upscroll: self.settings.upscroll,
                progress: (scene_time / length.max(1.0)).clamp(0.0, 1.0) as f32,
                beatmap: self.play_state.beatmap(),
                runtime_objects: self.play_state.objects(),
                current_time: scene_time,
                scroll_speed: self.scroll_speed / self.mods.rate,
                pressed_columns: &pressed,
                width: width as f32,
                height: height as f32,
                skin: self.skin.as_ref(),
                combo: self.hud_score.combo,
                combo_change_time: self.combo_change_time,
                hold_active: self.play_state.any_hold_active(),
                judgement: self.judgement,
                score: self.hud_score.total_score,
                accuracy: self.hud_score.accuracy,
            };
            let mut gameplay_scene = scene::build_scene(&input);
            ui::fade_scene(&mut gameplay_scene, foreground_alpha);
            let background_scene = self.ui_assets.as_ref().map(|assets| {
                ui::build_gameplay_background(
                    assets,
                    self.settings.background_brightness,
                    width as f32,
                    height as f32,
                )
            });
            let counting = self.resume_started.map(|t| t.elapsed().as_secs_f32());
            // The pause menu fades in, and fades out when resuming.
            let menu_alpha = match counting {
                Some(t) => 1.0 - t / 0.2,
                None => self.paused_at.elapsed().as_secs_f32() / 0.2,
            }
            .clamp(0.0, 1.0);
            let mut overlay = None;
            if self.paused_time.is_some() {
                if let Some(assets) = &self.ui_assets {
                    if menu_alpha > 0.0 {
                        let mut frame = ui::build_pause(
                            assets,
                            self.settings.background_brightness,
                            self.settings.volume,
                            width as f32,
                            height as f32,
                        );
                        let skin = self.skin_folder.clone().or_else(default_skin);
                        let name = skin
                            .as_deref()
                            .and_then(Path::file_name)
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        ui::add_pause_skin(
                            &mut frame,
                            assets,
                            &name,
                            width as f32,
                            height as f32,
                        );
                        if counting.is_none() {
                            hotspots = frame.hotspots.clone();
                        }
                        for vertex in &mut frame.scene.colored {
                            vertex.color[3] *= menu_alpha;
                        }
                        for vertex in &mut frame.scene.textured {
                            vertex.color[3] *= menu_alpha;
                        }
                        overlay = Some(frame.scene);
                    } else if let Some(t) = counting {
                        let left = 3000.0 * (1.0 - f64::from(t - 0.2) / 2.4);
                        let frame = ui::build_intro_overlay(assets, left, width as f32, height as f32);
                        overlay = Some(frame.scene);
                    }
                }
            }
            if self.watching.is_some() {
                if let Some(assets) = &self.ui_assets {
                    let label = ui::build_tag(
                        assets,
                        "REPLAY",
                        width as f32,
                        height as f32,
                    );
                    match &mut overlay {
                        Some(scene) => scene.textured.extend(label.textured),
                        None => overlay = Some(label),
                    }
                }
            }
            if self.input_test.visible {
                if let Some(assets) = &self.ui_assets {
                    let panel = ui::build_input_test(
                        assets,
                        &self.input_test.lines(self.fps),
                        width as f32,
                        height as f32,
                    );
                    match &mut overlay {
                        Some(scene) => scene.textured.extend(panel.textured),
                        None => overlay = Some(panel),
                    }
                }
            }
            renderer.render_layered(
                background_scene.as_ref(),
                Some(&gameplay_scene),
                overlay.as_ref(),
            )
        };
        self.ui_hotspots = hotspots;

        if let Err(error) = render_result {
            eprintln!("render error: {error:#}");
            event_loop.exit();
            return;
        }

        self.fps_frames += 1;
        let elapsed = self.fps_last_update.elapsed().as_secs_f32();

        if elapsed >= 0.5 {
            self.fps = self.fps_frames as f32 / elapsed;
            self.fps_frames = 0;
            self.fps_last_update = Instant::now();
            self.update_title();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.start_window(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
                self.update_title();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return;
                }

                let pressed = event.state == ElementState::Pressed;
                if pressed {
                    if event.physical_key == PhysicalKey::Code(KeyCode::F3) {
                        self.input_test.toggle();
                        return;
                    }
                    if let PhysicalKey::Code(code) = event.physical_key {
                        self.input_test.record(format!("KEY {}", key_code_label(code)));
                    }
                }
                if pressed && self.wake() {
                    return;
                }

                if self.screen == Screen::SongSelect && self.browser.searching {
                    if pressed && self.pending_start.is_none() {
                        match &event.logical_key {
                            Key::Named(NamedKey::Escape | NamedKey::Enter) => self.browser.searching = false,
                            Key::Named(NamedKey::Backspace) => { self.browser.query.pop(); self.browser.first = 0; self.rebuild_ui(); }
                            _ => {
                                if let Some(text) = &event.text {
                                    for c in text.chars().filter(|c| !c.is_control()) {
                                        if self.browser.query.chars().count() < 96 { self.browser.query.push(c); }
                                    }
                                    self.browser.first = 0;
                                    self.rebuild_ui();
                                }
                            }
                        }
                    }
                    return;
                }

                if self.name_input.is_some() {
                    if pressed {
                        match &event.logical_key {
                            Key::Named(NamedKey::Escape) => self.name_input = None,
                            Key::Named(NamedKey::Enter) => self.finish_name_input(),
                            Key::Named(NamedKey::Backspace) => {
                                if let Some((_, name)) = &mut self.name_input {
                                    name.pop();
                                }
                            }
                            _ => {
                                if let (Some((_, name)), Some(text)) =
                                    (&mut self.name_input, &event.text)
                                {
                                    // The UI font covers printable ASCII only.
                                    for c in text.chars().filter(|c| (' '..='~').contains(c)) {
                                        if name.len() < profiles::MAX_NAME {
                                            name.push(c);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    return;
                }

                if let Some(up) = self.capturing_volume {
                    if pressed {
                        if matches!(event.logical_key, Key::Named(NamedKey::Escape)) {
                            self.capturing_volume = None;
                        } else if let PhysicalKey::Code(code) = event.physical_key {
                            let other = if up {
                                self.settings.volume_down_key
                            } else {
                                self.settings.volume_up_key
                            };
                            if key_bind_allowed(code) && code != other {
                                if up {
                                    self.settings.volume_up_key = code;
                                } else {
                                    self.settings.volume_down_key = code;
                                }
                                self.capturing_volume = None;
                                self.settings.save();
                            }
                        }
                    }
                    return;
                }

                if self.capturing_key.is_some() {
                    if pressed {
                        if matches!(event.logical_key, Key::Named(NamedKey::Escape)) {
                            self.capturing_key = None;
                            self.keybind_notice = None;
                        } else if let PhysicalKey::Code(code) = event.physical_key {
                            if key_bind_allowed(code) {
                                let (layout, column) = self.capturing_key.unwrap();
                                let duplicate = match layout {
                                    0 => self
                                        .settings
                                        .keybinds_4k
                                        .iter()
                                        .enumerate()
                                        .any(|(index, key)| index != column && *key == code),
                                    _ => self
                                        .settings
                                        .keybinds_7k
                                        .iter()
                                        .enumerate()
                                        .any(|(index, key)| index != column && *key == code),
                                };
                                if duplicate {
                                    self.keybind_notice = Some("KEY ALREADY USED".to_owned());
                                } else {
                                    match layout {
                                        0 => self.settings.keybinds_4k[column] = code,
                                        _ => self.settings.keybinds_7k[column] = code,
                                    }
                                    self.capturing_key = None;
                                    self.keybind_notice = None;
                                    self.settings.save();
                                }
                            } else {
                                self.keybind_notice = Some("KEY RESERVED FOR NAVIGATION".to_owned());
                            }
                        }
                        self.rebuild_ui();
                    }
                    return;
                }

                // Volume keys work on every screen, but a lane key wins in play.
                if pressed {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        let playing = self.screen == Screen::Gameplay
                            && self.paused_time.is_none()
                            && self.results.is_none();
                        let columns = self.play_state.beatmap().total_columns();
                        let is_lane = playing
                            && self
                                .settings
                                .manual_keys(columns)
                                .is_some_and(|keys| keys.contains(&code));
                        if let Some(direction) = self.volume_direction(code) {
                            if !is_lane {
                                self.step_volume(direction);
                                return;
                            }
                        }
                    }
                }

                let lane_key = self.screen == Screen::Gameplay
                    && self.paused_time.is_none()
                    && self.results.is_none()
                    && matches!(event.physical_key, PhysicalKey::Code(code)
                        if self.manual_column_for_key(code).is_some());
                if pressed && !lane_key {
                    if matches!(
                        event.logical_key,
                        Key::Named(
                            NamedKey::ArrowUp
                                | NamedKey::ArrowDown
                                | NamedKey::ArrowLeft
                                | NamedKey::ArrowRight
                        )
                    ) {
                        self.pack_scroll = None;
                        self.difficulty_scroll = None;
                    }
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape) => {
                            match self.screen {
                                Screen::MainMenu => event_loop.exit(),
                                Screen::SongSelect => {
                                    self.handle_ui_action(UiAction::BackToMenu, event_loop)
                                }
                                Screen::Settings => {
                                    self.handle_ui_action(UiAction::SettingsBack, event_loop)
                                }
                                Screen::LibrarySettings => self.handle_ui_action(UiAction::LibraryBack, event_loop),
                                Screen::KeyBinds => {
                                    self.handle_ui_action(UiAction::KeyBindsBack, event_loop);
                                }
                                Screen::SkinPrompt => self.handle_ui_action(UiAction::SkinImportCancel, event_loop),
                                Screen::Profiles => {
                                    self.handle_ui_action(UiAction::ProfilesBack, event_loop)
                                }
                                Screen::ModeSelect => {
                                    self.handle_ui_action(UiAction::ModeSelectBack, event_loop);
                                }
                                Screen::Gameplay => {
                                    if self.results.is_some() && !self.failed {
                                        self.handle_ui_action(UiAction::ResultsBack, event_loop);
                                    } else if self.failed {
                                        self.handle_ui_action(UiAction::FailBack, event_loop);
                                    } else if self.paused_time.is_some() {
                                        self.handle_ui_action(UiAction::PauseResume, event_loop);
                                    } else {
                                        self.pause_gameplay();
                                    }
                                }
                            }
                            return;
                        }
                        Key::Named(NamedKey::F1) => self.cycle_resolution(),
                        Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
                        Key::Character(character)
                            if self.screen == Screen::MainMenu
                                && character.as_str().eq_ignore_ascii_case("s") =>
                        {
                            self.handle_ui_action(UiAction::OpenSettings, event_loop);
                            return;
                        }
                        Key::Character(character)
                            if matches!(self.screen, Screen::MainMenu | Screen::SongSelect)
                                && character.as_str().eq_ignore_ascii_case("m") =>
                        {
                            self.handle_ui_action(UiAction::OpenModeSelect, event_loop);
                            return;
                        }
                        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                            match self.screen {
                                Screen::MainMenu => {
                                    self.handle_ui_action(UiAction::PlayGame, event_loop)
                                }
                                Screen::SongSelect => {
                                    self.handle_ui_action(UiAction::StartSelected, event_loop)
                                }
                                Screen::SkinPrompt => self.finish_skin_prompt(true),
                                Screen::Gameplay if self.results.is_some() || self.failed => {
                                    self.handle_ui_action(UiAction::ResultsRetry, event_loop)
                                }
                                Screen::Gameplay if self.paused_time.is_some() => {
                                    self.request_resume()
                                }
                                _ => {}
                            }
                            return;
                        }
                        Key::Named(NamedKey::ArrowUp)
                            if self.screen == Screen::SongSelect =>
                        {
                            if let Some((p, d)) = self.browser.step((self.selected_pack, self.selected_difficulty), -1) {
                                self.handle_ui_action(UiAction::SelectChart(p, d), event_loop);
                            }
                            return;
                        }
                        Key::Named(NamedKey::ArrowDown)
                            if self.screen == Screen::SongSelect =>
                        {
                            if let Some((p, d)) = self.browser.step((self.selected_pack, self.selected_difficulty), 1) {
                                self.handle_ui_action(UiAction::SelectChart(p, d), event_loop);
                            }
                            return;
                        }
                        Key::Named(NamedKey::ArrowLeft)
                            if self.screen == Screen::SongSelect =>
                        {
                            if let Some((p, d)) = self.browser.step((self.selected_pack, self.selected_difficulty), -1) {
                                self.handle_ui_action(UiAction::SelectChart(p, d), event_loop);
                            }
                            return;
                        }
                        Key::Named(NamedKey::ArrowRight)
                            if self.screen == Screen::SongSelect =>
                        {
                            if let Some((p, d)) = self.browser.step((self.selected_pack, self.selected_difficulty), 1) {
                                self.handle_ui_action(UiAction::SelectChart(p, d), event_loop);
                            }
                            return;
                        }
                        Key::Named(NamedKey::Tab)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none()
                                && self.results.is_none()
                                && self.watching.is_none() =>
                        {
                            self.toggle_mode()
                        }
                        Key::Character(character)
                            if self.paused_time.is_some()
                                && character.as_str().eq_ignore_ascii_case("r") =>
                        {
                            self.handle_ui_action(UiAction::PauseRetry, event_loop);
                            return;
                        }
                        Key::Character(character)
                            if self.paused_time.is_some()
                                && character.as_str().eq_ignore_ascii_case("m") =>
                        {
                            self.handle_ui_action(UiAction::PauseMainMenu, event_loop);
                            return;
                        }
                        Key::Character(character)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none()
                                && (character.as_str() == "[" || character.as_str() == "{") =>
                        {
                            self.change_scroll_speed(-1.0);
                        }
                        Key::Character(character)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none()
                                && (character.as_str() == "]" || character.as_str() == "}") =>
                        {
                            self.change_scroll_speed(1.0);
                        }
                        _ => {}
                    }
                }

                if self.screen != Screen::Gameplay
                    || self.paused_time.is_some()
                    || self.failed
                    || self.results.is_some()
                    || self.mode != PlayMode::Play
                    || self.watching.is_some()
                {
                    return;
                }

                let PhysicalKey::Code(key) = event.physical_key else {
                    return;
                };

                let Some(column) = self.manual_column_for_key(key) else {
                    return;
                };

                let time = self.current_time();

                if pressed {
                    if !self.manual_pressed[column] {
                        self.manual_pressed[column] = true;
                        self.play_state.update(time);
                        self.play_state.press(column as i32, time);
                        self.input_log.push(profiles::Input {
                            time,
                            column: column as i32,
                            pressed: true,
                        });
                    }
                } else if self.manual_pressed[column] {
                    self.manual_pressed[column] = false;
                    self.play_state.release(column as i32, time);
                    self.input_log.push(profiles::Input {
                        time,
                        column: column as i32,
                        pressed: false,
                    });
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.wake() || self.screen != Screen::SongSelect {
                    return;
                }
                let moved = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => position.y as f32,
                };
                if moved != 0.0 {
                    self.scroll_list(moved < 0.0);
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.handle_dropped_file(path);
            }
            WindowEvent::CursorLeft { .. } => {
                self.finish_browser_scrub();
                self.mouse_down = false;
                self.pointer = (-1.0, -1.0);
                self.browser.set_hover(None);
                self.hovered = None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x as f32, position.y as f32);
                // Ignore sensor jitter so it cannot keep the menu awake.
                let moved = (x - self.pointer.0).hypot(y - self.pointer.1) > 2.0;
                self.pointer = (x, y);
                if self.browser.scrubbing() {
                    let (width, height) = self.renderer.as_ref().map_or((1366, 768), Renderer::size);
                    let scale = (width as f32 / 1366.0).min(height as f32 / 768.0);
                    let local_x = (x - (width as f32 - 1366.0 * scale) * 0.5) / scale;
                    self.drag_browser_scrub(song_select::seek_percent(local_x));
                    return;
                }
                if moved && self.wake() {
                    return;
                }
                let under = self
                    .ui_hotspots
                    .iter()
                    .rev()
                    .find(|hotspot| hotspot.contains(x, y))
                    .map(|hotspot| hotspot.action);
                match under {
                    Some(action @ (UiAction::BrightnessSet(_) | UiAction::VolumeSet(_))) => {
                        if self.mouse_down {
                            self.handle_ui_action(action, event_loop);
                        }
                    }
                    Some(UiAction::SeekSongPercent(_)) => {},
                    Some(action) if self.hovered != Some(action) => self.play_sound(Sound::Hover),
                    _ => {}
                }
                self.hovered = under;
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                self.mouse_down = false;
                self.finish_browser_scrub();
            }
            WindowEvent::Focused(false) => {
                self.mouse_down = false;
                self.finish_browser_scrub();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.mouse_down = true;
                self.input_test.record("MOUSE CLICK".to_owned());
                if self.wake() {
                    return;
                }
                let (x, y) = self.pointer;
                self.click_at(x, y, event_loop);
            }
            WindowEvent::RedrawRequested => self.render_frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = &self.window else {
            return;
        };
        let cap = effective_fps_cap(
            self.settings.fps_cap,
            self.settings.menu_fps_cap,
            self.idle_screen(),
        );
        // Never sleep through a whole frame here: a key or click must be able
        // to wake the loop at once. Only the last millisecond is paced.
        if let Some(last_frame) = self.last_frame.filter(|_| cap > 0) {
            let deadline = last_frame + Duration::from_secs_f64(1.0 / f64::from(cap));
            let early = deadline - Duration::from_millis(1);
            if Instant::now() < early {
                event_loop.set_control_flow(ControlFlow::WaitUntil(early));
                return;
            }
            pace_frame(last_frame, cap);
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        window.request_redraw();
    }
}

/// The logo shown in the title bar and taskbar.
fn load_window_icon() -> Option<winit::window::Icon> {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .to_rgba8();
    let (width, height) = image.dimensions();
    winit::window::Icon::from_rgba(image.into_raw(), width, height).ok()
}

fn main() -> Result<()> {
    storage::prepare(library::bundled_maps_dir(), default_skin());
    let mut config = Config::parse()?;
    let mut settings = Settings::load();
    // Left behind if the last full-screen session froze or was killed: start
    // in a window so the player cannot get trapped again.
    if fullscreen_marker().is_some_and(|path| path.is_file()) {
        settings.fullscreen = false;
        settings.save();
        set_fullscreen_marker(false);
    }
    settings.apply_cli(&config);

    // Saved settings provide the defaults; explicit command-line values win.
    config.resolution = settings.resolution;
    config.scroll_speed = settings.scroll_speed;
    config.fullscreen = settings.fullscreen;
    config.fps_cap = settings.fps_cap;
    config.menu_fps_cap = settings.menu_fps_cap;
    config.pacing = settings.pacing;
    config.auto = settings.auto_play;
    config.mods.rate = settings.rate;

    // A saved, imported skin wins over the bundled default unless the user
    // explicitly passed --skin for this launch.
    if !config.skin_explicit {
        if let Some(skin) = settings
            .skin
            .clone()
            .filter(|path| path.join("skin.ini").is_file())
        {
            config.skin = Some(skin);
        }
    }
    settings.skin = config.skin.clone();

    let library = Library::load_all();
    let (game, screen) = if config.map.is_some() || library.packs.is_empty() {
        (load_game(&config)?, Screen::Gameplay)
    } else {
        let game = if let Some(difficulty) = library.first_difficulty() {
            load_game_source(Some(&difficulty.osu_path), None)?
        } else {
            load_game(&config)?
        };
        (game, Screen::MainMenu)
    };
    let mut app = App::new(config, game, library, screen, settings);

    let event_loop = EventLoop::new().context("create winit event loop")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app).context("run OZtapM window")?;
    // A normal exit: full screen is safe to restore next time.
    set_fullscreen_marker(false);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_crossfade_is_requested_in_both_menu_directions() {
        assert!(slow_wallpaper_transition(Screen::MainMenu, Screen::SongSelect));
        assert!(slow_wallpaper_transition(Screen::SongSelect, Screen::MainMenu));
        assert!(!slow_wallpaper_transition(Screen::MainMenu, Screen::Settings));
        assert!(!slow_wallpaper_transition(Screen::Gameplay, Screen::MainMenu));
    }

    #[test]
    fn external_songs_are_opt_in_and_offline_selection_survives_settings_reload() {
        assert!(Settings::default().osu_songs.is_none());
        let path = PathBuf::from(r"Z:\osu! offline = test\Songs");
        let mut settings = Settings::default();
        settings.osu_songs = Some(path.clone());
        assert_eq!(Settings::from_text(&settings.to_text()).osu_songs, Some(path));
        settings.osu_songs = None;
        assert!(Settings::from_text(&settings.to_text()).osu_songs.is_none());
        assert!(Settings::from_text("osu_songs=bad\u{0}path\n").osu_songs.is_none());
    }

    #[test]
    fn back_actions_use_the_supplied_wav_and_forward_actions_do_not() {
        for action in [UiAction::BackToMenu, UiAction::SettingsBack, UiAction::LibraryBack,
            UiAction::KeyBindsBack, UiAction::ModeSelectBack, UiAction::ProfilesBack,
            UiAction::ResultsBack, UiAction::FailBack, UiAction::PauseMainMenu, UiAction::SkinImportCancel,
            UiAction::PauseResume] {
            assert_eq!(action_sound(action), Sound::Back, "{action:?}");
        }
        assert_eq!(action_sound(UiAction::PlayGame), Sound::Select);
        assert_eq!(action_sound(UiAction::ChooseSongsFolder), Sound::Select);
        assert_eq!(action_sound(UiAction::FrameRateNext), Sound::Switch);
        use sha2::{Digest, Sha256};
        assert_eq!(format!("{:x}", Sha256::digest(crate::menu_back::WAV)),
            "0457838de53a1027569871234c9b0e5b521a37106a4c741ccb103af6e9f8941e");
        let decoder = rodio::Decoder::try_from(std::io::Cursor::new(crate::menu_back::WAV)).unwrap();
        use rodio::Source;
        assert_eq!(decoder.sample_rate().get(), 9270);
        assert_eq!(decoder.channels().get(), 1);
        assert!(decoder.total_duration().unwrap().as_secs_f64() < 2.0);
    }

    #[test]
    fn library_controls_have_scaled_non_overlapping_targets() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        for (width, height) in [(1366.0, 768.0), (1280.0, 720.0), (2560.0, 1080.0)] {
            let settings = ui::build_settings(&assets, &Settings::default(), width, height);
            assert!(settings.hotspots.iter().any(|h| h.action == UiAction::OpenLibrary));
            let frame = ui::build_library_settings(&assets, Some(Path::new("Songs")), "Ready", None, true, width, height);
            for action in [UiAction::ChooseSongsFolder, UiAction::RescanSongs, UiAction::DisconnectSongs, UiAction::LibraryBack] {
                let hit = frame.hotspots.iter().find(|h| h.action == action).unwrap();
                let center = (hit.x + hit.width * 0.5, hit.y + hit.height * 0.5);
                assert_eq!(frame.hotspots.iter().filter(|h| h.contains(center.0, center.1)).count(), 1);
                assert!(hit.x >= 0.0 && hit.y >= 0.0 && hit.x + hit.width <= width && hit.y + hit.height <= height);
            }
        }
        let frame = ui::build_library_settings(&assets, None, "Not connected", None, false, 1280.0, 720.0);
        assert!(!frame.hotspots.iter().any(|h| matches!(h.action, UiAction::RescanSongs | UiAction::DisconnectSongs)));
        let progress = library_source::ScanProgress::default();
        let frame = ui::build_library_settings(&assets, Some(Path::new("Songs")), "Finding charts",
            Some(&progress), true, 1280.0, 720.0);
        assert!(!frame.hotspots.iter().any(|h| h.action == UiAction::RescanSongs));
        for action in [UiAction::ChooseSongsFolder, UiAction::DisconnectSongs, UiAction::PlayGame, UiAction::LibraryBack] {
            assert!(frame.hotspots.iter().any(|h| h.action == action), "{action:?}");
        }
    }

    #[test]
    fn upscroll_settings_round_trip_and_default_to_downscroll() {
        assert!(!Settings::from_text("scroll_speed=25\n").upscroll);
        assert!(!Settings::from_text("upscroll=invalid\n").upscroll);
        let settings = Settings::from_text("upscroll=true\nscroll_speed=31\n");
        let loaded = Settings::from_text(&settings.to_text());
        assert!(loaded.upscroll);
        assert_eq!(loaded.scroll_speed, 31.0);
        assert!(!Settings::from_text("upscroll=false\n").upscroll);
    }

    #[test]
    fn github_button_and_upscroll_control_have_scaled_click_targets() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let mut frame = ui::build_settings(&assets, &Settings::default(), 1366.0, 768.0);
        assert!(frame.hotspots.iter().any(|h| h.action == UiAction::ToggleUpscroll && h.contains(1100.0, 660.0)));
        for (width, height) in [(1366.0, 768.0), (1280.0, 720.0), (2560.0, 1080.0)] {
            frame.hotspots.clear();
            ui::add_update_button(&mut frame, &assets, "CHECK FOR UPDATES", false, width, height);
            let hit = frame.hotspots.iter().find(|h| h.action == UiAction::CheckGithubUpdate).unwrap();
            assert!(hit.x > width * 0.9 && hit.y > height * 0.9);
            assert!(hit.x + hit.width <= width && hit.y + hit.height <= height);
            assert!(hit.contains(hit.x + hit.width * 0.5, hit.y + hit.height * 0.5));
        }
        frame.hotspots.clear();
        ui::add_update_button(&mut frame, &assets, "CHECKING...", true, 1366.0, 768.0);
        assert!(frame.hotspots.is_empty());
    }

    #[test]
    fn parses_resolution_values() {
        assert_eq!(parse_resolution("1280x720").unwrap(), (1280, 720));
        assert_eq!(parse_resolution("1600X900").unwrap(), (1600, 900));
    }

    #[test]
    fn rejects_invalid_resolution_values() {
        assert!(parse_resolution("1280").is_err());
        assert!(parse_resolution("0x720").is_err());
        assert!(parse_resolution("abcx720").is_err());
    }

    #[test]
    fn manual_key_layouts_use_the_standard_four_key_default() {
        assert_eq!(manual_keys(4).unwrap(), KEYS_4K.as_slice());
        assert_eq!(manual_keys(4).unwrap()[0], KeyCode::KeyD);
        assert_eq!(manual_keys(4).unwrap()[3], KeyCode::KeyK);
        assert!(manual_keys(3).is_none());
        assert!(manual_keys(18).is_none());
    }

    #[test]
    fn play_mode_labels_are_stable() {
        assert_eq!(PlayMode::Auto.label(), "AUTO");
        assert_eq!(PlayMode::Play.label(), "PLAY");
    }

    #[test]
    fn key_bind_names_round_trip() {
        for key in [
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::KeyF,
            KeyCode::Space,
            KeyCode::KeyJ,
            KeyCode::KeyK,
            KeyCode::KeyL,
            KeyCode::Semicolon,
            KeyCode::Comma,
            KeyCode::F5,
        ] {
            let label = key_code_label(key);
            assert_eq!(key_code_from_name(&label), Some(key), "round trip {label}");
        }
    }

    #[test]
    fn every_map_gets_at_least_a_four_second_intro() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/maps/05_4k_ln_dan_v2_stage3/stage3-02.osu");
        let game = load_game_source(Some(&path), None).unwrap();
        let intro = game.intro_delay;
        let notes = game
            .beatmap
            .hit_objects
            .first()
            .map(|object| object.start_time())
            .unwrap()
            - game.song_start;
        assert!(intro + notes >= 3999.0, "intro {intro} + notes {notes}");
    }

    #[test]
    fn settings_key_binds_feed_manual_columns() {
        let mut settings = Settings::default();
        assert_eq!(settings.manual_keys(4).unwrap()[0], KeyCode::KeyD);
        settings.keybinds_4k[0] = KeyCode::KeyR;
        assert_eq!(settings.manual_keys(4).unwrap()[0], KeyCode::KeyR);
        assert!(settings.manual_keys(7).is_some());
        assert!(FPS_CAPS.contains(&0));
        assert_eq!(Settings::default().fps_cap, DEFAULT_FPS_CAP);
        assert_eq!(Settings::default().menu_fps_cap, DEFAULT_MENU_FPS_CAP);
        assert!(!Settings::default().auto_play);
        assert!((Settings::default().rate - 1.0).abs() < 1e-9);
    }

    #[test]
    fn fail_screen_buttons_are_present_and_clickable() {
        let skin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../skins/foxy2920");
        let assets = ui::UiAssets::build(&skin, None, &[]).unwrap();
        let frame = ui::build_fail_screen(&assets, "test map", 1280.0, 720.0);
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::FailRetry && hotspot.contains(683.0, 401.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::FailBack));
    }

    #[test]
    fn pause_overlay_buttons_cover_the_visible_rows() {
        let skin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../skins/foxy2920");
        let assets = ui::UiAssets::build(&skin, None, &[]).unwrap();
        let frame = ui::build_pause(&assets, 0.55, 1.0, 1280.0, 720.0);
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseResume && hotspot.contains(640.0, 310.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseRetry && hotspot.contains(640.0, 436.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseMainMenu && hotspot.contains(640.0, 562.0)));
    }
}
