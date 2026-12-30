mod audio;
mod library;
mod pacing;
mod renderer;
mod results;
mod scene;
mod skin;
mod skin_store;
mod storage;
mod ui;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use audio::AudioPlayer;
use oztapm_engine::hit_result::HitResult;
use oztapm_engine::legacy_beatmap_decoder::LegacyBeatmapDecoder;
use oztapm_engine::mania_auto_generator::ManiaAutoGenerator;
use oztapm_engine::mania_beatmap::ManiaBeatmap;
use oztapm_engine::mania_beatmap_converter::ManiaBeatmapConverter;
use oztapm_engine::mania_health::ManiaHealthState;
use oztapm_engine::mania_play::{ManiaPlayState, ManiaResultPart};
use oztapm_engine::mania_replay::ManiaReplay;
use oztapm_engine::mania_score::ManiaScoreState;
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
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};
use zip::ZipArchive;

const DEFAULT_RESOLUTION: (u32, u32) = (1280, 720);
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
    beatmap: ManiaBeatmap,
    replay: ManiaReplay,
    song_start: f64,
    intro_delay: f64,
    label: String,
    audio_path: Option<PathBuf>,
    background_path: Option<PathBuf>,
}

fn parse_map_audio_file(map_path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(map_path).ok()?;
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
    let candidate = map_path.parent()?.join(audio_file);
    candidate.is_file().then_some(candidate)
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
                let text = fs::read_to_string(&entry)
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
                let text = fs::read_to_string(path)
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
    let intro_delay = 3000.0;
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
        let candidate = directory.join(audio_file);
        if candidate.is_file() {
            Some(candidate)
        } else {
            eprintln!("audio file not found: {}", candidate.display());
            None
        }
    });
    if let Some(audio) = &audio_path {
        println!("audio: {}", audio.display());
    }
    let background_path = map_dir.as_ref().and_then(|directory| {
        let background_file = mania.metadata.background_file.trim();
        if background_file.is_empty() {
            return None;
        }
        let candidate = directory.join(background_file);
        candidate.is_file().then_some(candidate)
    });

    Ok(LoadedGame {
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
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("osz");
    let safe_stem: String = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    let directory_name = if safe_stem.is_empty() {
        "map".to_owned()
    } else {
        safe_stem
    };
    let mut cache_roots = Vec::new();
    if let Some(overridden) = env::var_os("OZTAPM_OSZ_CACHE") {
        cache_roots.push(PathBuf::from(overridden));
    }
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        cache_roots.push(PathBuf::from(local_app_data).join("OZtapM").join("osz-cache"));
    }
    cache_roots.push(env::temp_dir().join("OZtapM-osz-cache"));
    if let Some(parent) = path.parent() {
        cache_roots.push(parent.join(".oztapm-osz-cache"));
    }
    if let Ok(current_dir) = env::current_dir() {
        cache_roots.push(current_dir.join(".oztapm-osz-cache"));
    }

    let mut directory = None;
    let mut last_error = None;
    for cache_root in cache_roots {
        let candidate = cache_root.join(&directory_name);
        if candidate.exists() {
            if let Err(error) = fs::remove_dir_all(&candidate) {
                last_error = Some(error);
                continue;
            }
        }
        match fs::create_dir_all(&candidate) {
            Ok(()) => {
                directory = Some(candidate);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let directory = directory.ok_or_else(|| {
        anyhow!(
            "could not create an osz cache directory: {}",
            last_error
                .map(|error| error.to_string())
                .unwrap_or_else(|| "no usable cache location".to_owned())
        )
    })?;

    let archive_file =
        fs::File::open(path).with_context(|| format!("open osz {}", path.display()))?;
    let mut archive = ZipArchive::new(archive_file)
        .with_context(|| format!("read osz archive {}", path.display()))?;
    let mut maps = Vec::new();

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .with_context(|| format!("read osz entry {index}"))?;
        let Some(relative) = entry.enclosed_name().map(|name| name.to_path_buf()) else {
            continue;
        };
        if relative.components().count() == 0 {
            continue;
        }

        let output = directory.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&output)?;
            continue;
        }

        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut destination = fs::File::create(&output)
            .with_context(|| format!("extract osz entry {}", output.display()))?;
        std::io::copy(&mut entry, &mut destination)
            .with_context(|| format!("write osz entry {}", output.display()))?;

        if relative
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("osu"))
        {
            maps.push(relative);
        }
    }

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
    KeyBinds,
    ModeSelect,
    SkinPrompt,
    Gameplay,
}

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) scroll_speed: f64,
    pub(crate) resolution: (u32, u32),
    pub(crate) fps_cap: u32,
    pub(crate) menu_fps_cap: u32,
    pub(crate) pacing: PacingMode,
    pub(crate) fullscreen: bool,
    pub(crate) auto_play: bool,
    pub(crate) rate: f64,
    pub(crate) background_brightness: f64,
    pub(crate) skin: Option<PathBuf>,
    pub(crate) keybinds_4k: [KeyCode; 4],
    pub(crate) keybinds_7k: [KeyCode; 7],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scroll_speed: DEFAULT_SCROLL_SPEED,
            resolution: DEFAULT_RESOLUTION,
            fps_cap: DEFAULT_FPS_CAP,
            menu_fps_cap: DEFAULT_MENU_FPS_CAP,
            pacing: PacingMode::LowLatency,
            fullscreen: false,
            auto_play: false,
            rate: 1.0,
            background_brightness: 0.55,
            skin: None,
            keybinds_4k: KEYS_4K,
            keybinds_7k: KEYS_7K,
        }
    }
}

impl Settings {
    fn load() -> Self {
        let mut settings = Self::default();
        let Some(path) = settings_path() else {
            return settings;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return settings;
        };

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
                "fullscreen" => {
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

    fn save(&self) {
        let Some(path) = settings_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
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
            "scroll_speed={}\nresolution={}x{}\nfps_cap={}\nmenu_fps_cap={}\npacing={}\nfullscreen={}\nauto_play={}\nrate={}\nbackground_brightness={}\nskin={}\nkeys_4k={}\nkeys_7k={}\n",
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
            keys_7k
        );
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
                | KeyCode::Tab
                | KeyCode::BracketLeft
                | KeyCode::BracketRight
                | KeyCode::Comma
                | KeyCode::Period
        )
}

fn key_code_from_name(name: &str) -> Option<KeyCode> {
    let upper = name.trim().to_ascii_uppercase();
    Some(match upper.as_str() {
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
    menu_song: bool,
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
    music_duck: f32,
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
    keybind_notice: Option<String>,
    pending_skin: Option<PathBuf>,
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

        Self {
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
            menu_song: false,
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
            music_duck: 0.0,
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
            keybind_notice: None,
            pending_skin: None,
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
            return self.song_start;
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
                if let Err(error) = player.start(preview_start, 1.0) {
                    eprintln!("song preview failed: {error:#}");
                } else {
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
        // Menu music lives in `audio`; on song select only the preview may play.
        if self.screen == Screen::SongSelect {
            if let Some(audio) = &mut self.audio {
                audio.stop();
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
            self.preview_volume = (elapsed / 0.28).clamp(0.0, 1.0) * 0.62;
            audio.set_volume(self.preview_volume);
            if elapsed >= 0.28 {
                self.preview_fade_in_started = None;
            }
        }
    }

    fn start_menu_song(&mut self) {
        let songs: Vec<&PathBuf> = self
            .library
            .packs
            .iter()
            .flat_map(|pack| pack.difficulties.first().map(|d| &d.osu_path))
            .collect();
        if songs.is_empty() {
            return;
        }
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as usize / 100);
        let Some(path) = parse_map_audio_file(songs[seed % songs.len()]) else {
            return;
        };
        if let Ok(mut player) = AudioPlayer::new(path) {
            if player.start(0.0, 1.0).is_ok() {
                player.set_volume(0.0);
                self.audio = Some(player);
                self.music_duck = 0.0;
            }
        }
    }

    fn update_music_duck(&mut self) {
        if self.screen == Screen::MainMenu && !self.menu_song {
            self.menu_song = true;
            self.start_menu_song();
        }
        let target = if self.preview_audio.is_some()
            && self.preview_fade_out_started.is_none()
        {
            0.35
        } else {
            1.0
        };
        let target = if self.screen != Screen::Gameplay { 0.2 } else { target };
        let delta = target - self.music_duck;
        self.music_duck += delta.clamp(-0.04, 0.04);
        if let Some(audio) = &mut self.audio {
            audio.set_volume(self.music_duck);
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

    fn rebuild_ui(&mut self) {
        let folder = self.skin_folder.clone().or_else(default_skin);
        let Some(folder) = folder else {
            eprintln!("menu unavailable: no skin folder");
            return;
        };
        self.clamp_selection();
        let background = match self.screen {
            Screen::MainMenu | Screen::Settings | Screen::KeyBinds | Screen::SkinPrompt => None,
            Screen::SongSelect | Screen::ModeSelect => self
                .library
                .difficulty(self.selected_pack, self.selected_difficulty)
                .and_then(|difficulty| difficulty.background_path.clone()),
            Screen::Gameplay => self.background_path.clone(),
        };

        match UiAssets::build(&folder, background.as_deref()) {
            Ok(mut assets) => {
                if let Some(renderer) = &mut self.renderer {
                    let atlas = assets.take_atlas();
                    if let Err(error) = renderer.set_ui_atlas(atlas) {
                        eprintln!("UI atlas upload failed: {error:#}");
                        return;
                    }
                }
                self.ui_assets = Some(assets);
            }
            Err(error) => eprintln!("UI assets unavailable: {error:#}"),
        }
    }

    fn start_song(&mut self, difficulty: &library::SongDifficulty) -> Result<()> {
        let game = load_game_source(Some(&difficulty.osu_path), None)?;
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
            eprintln!(
                "skin saved, but its mania section could not be loaded for the current key count: {error:#}"
            );
        }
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
                match skin_store::import_osk(&path) {
                    Ok(folder) => self.apply_skin_folder(folder),
                    Err(error) => eprintln!("skin import failed: {error:#}"),
                }
            }
        }

        self.screen = return_screen;
        self.rebuild_ui();
        if should_resume && self.screen == Screen::Gameplay {
            self.request_resume();
        }
    }

    fn import_dropped_map(&mut self, path: PathBuf) {
        let folder = match library::import_map_file(&path) {
            Ok(folder) => folder,
            Err(error) => {
                eprintln!("map import failed: {error:#}");
                return;
            }
        };

        self.library = Library::load_all();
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

    fn handle_dropped_file(&mut self, path: PathBuf) {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "osz" | "osu" => self.import_dropped_map(path),
            "osk" => self.begin_skin_prompt(path),
            _ => eprintln!(
                "ignored dropped file {} (supported: .osz, .osu, .osk)",
                path.display()
            ),
        }
    }

    fn go_to_main_menu(&mut self) {
        self.pending_start = None;
        self.resume_started = None;
        let from_menu = self.screen != Screen::Gameplay && self.screen != Screen::SongSelect;
        self.screen = Screen::MainMenu;
        self.start_transition();
        self.paused_time = None;
        self.results = None;
        self.failed = false;
        self.clock_start = None;
        self.intro_started_at = None;
        self.clock_map_offset = 0.0;
        self.capturing_key = None;
        self.keybind_notice = None;
        // Keep the chosen song (or the menu song) playing; never restart it.
        let chosen = self.preview_audio.take();
        let keep_current = from_menu && self.audio.is_some();
        self.stop_song_preview();
        self.menu_song = true;
        if let Some(player) = chosen {
            self.audio = Some(player);
            self.music_duck = 0.35;
        } else if !keep_current {
            if let Some(audio) = &mut self.audio {
                audio.stop();
            }
            self.music_duck = 0.0;
            if let Some(path) = self.map_audio_path.clone() {
                if let Ok(mut player) = AudioPlayer::new(path) {
                    let _ = player.start(0.0, 1.0);
                    player.set_volume(0.0);
                    self.audio = Some(player);
                }
            }
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }
        self.rebuild_ui();
    }

    fn pause_gameplay(&mut self) {
        if self.screen != Screen::Gameplay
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
        self.clock_map_offset = paused - self.song_start;
        self.clock_start = Some(Instant::now());
        if let Some(audio) = &mut self.audio {
            if let Err(error) = audio.start(paused, self.mods.rate) {
                eprintln!("audio resume failed: {error:#}");
            }
        }
    }

    fn handle_ui_action(&mut self, action: UiAction, event_loop: &ActiveEventLoop) {
        if matches!(
            action,
            UiAction::PauseResume
                | UiAction::PauseRetry
                | UiAction::PauseMainMenu
                | UiAction::ResultsRetry
                | UiAction::ResultsBack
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
        match action {
            UiAction::PlayGame => {
                if self.library.packs.is_empty() {
                    return;
                }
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
                let target = f32::from(step) * 0.05;
                let change = target - self.settings.background_brightness as f32;
                self.adjust_background_brightness(change as _);
            }
            UiAction::BrightnessDown => self.adjust_background_brightness(-0.05),
            UiAction::BrightnessUp => self.adjust_background_brightness(0.05),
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
                self.pending_start.get_or_insert_with(Instant::now);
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
            UiAction::PauseMainMenu => self.go_to_main_menu(),
            UiAction::ResultsRetry | UiAction::FailRetry => {
                self.start_transition();
                self.restart_playback();
            }
            UiAction::ResultsBack | UiAction::FailBack => self.go_to_main_menu(),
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
            eprintln!("click at ({x:.0}, {y:.0}) had no hotspot");
            return;
        };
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
        } else if self.screen == Screen::KeyBinds {
            "KEY BINDS"
        } else if self.screen == Screen::ModeSelect {
            "MODE / SPEED"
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
            "OZtapM | {:.0} FPS | {}x{} | scroll {:.1} | rate {:.2}x{} | {} | {} ({:.2}%) x{} | {} | {}",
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
        if fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else {
            window.set_fullscreen(None);
            let (width, height) = self.settings.resolution;
            let _ = window.request_inner_size(PhysicalSize::new(width, height));
        }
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
        if self.results.is_some() {
            return;
        }

        self.health = ManiaHealthState::from_play_state_with_mods(&self.play_state, self.mods);
        let failed = failed || self.health.has_failed;
        self.failed = failed;
        let score = ManiaScoreState::from_play_state(&self.play_state);

        let mut assets = None;
        if let Some(folder) = self.skin_folder.clone() {
            match results::load_results_assets(&folder, (!failed).then_some(score.rank)) {
                Ok(loaded) => {
                    if let Some(renderer) = self.renderer.as_mut() {
                        match renderer.set_results_atlas(loaded.atlas) {
                            Ok(()) => assets = Some(loaded.images),
                            Err(error) => {
                                eprintln!("failed to upload stable results atlas: {error:#}");
                            }
                        }
                    }
                }
                Err(error) => {
                    eprintln!(
                        "stable results assets unavailable, using text results screen: {error:#}"
                    );
                }
            }
        }

        self.results = Some(ResultsData {
            failed,
            score,
            health: self.health.health,
            rate: self.mods.rate,
            fail_mods: self.mods.fail_mods_label(),
            label: self.label.clone(),
            creator: self.play_state.beatmap().metadata.creator.clone(),
            auto: self.mode == PlayMode::Auto,
            assets,
        });

        self.paused_time = None;
        if let Some(audio) = &mut self.audio {
            audio.stop();
        }
        self.update_title();
    }

    fn show_failure(&mut self, real_time: f64) {
        self.results = None;
        self.failed = true;
        self.failed_time = Some(real_time);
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
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_results_atlas();
        }

        let beatmap = self.play_state.beatmap().clone();
        let column_count = beatmap.total_columns().max(1) as usize;
        self.play_state = ManiaPlayState::new(beatmap);
        self.health = ManiaHealthState::new_with_mods(self.play_state.beatmap(), self.mods);
        self.health_sequence = 0;
        self.hud_score = ManiaScoreState::new(self.play_state.beatmap());
        self.hud_sequence = 0;
        self.hud_last_update = Instant::now();
        self.combo_change_time = None;
        self.judgement = None;
        self.results = None;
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
        let brightness = (self.settings.background_brightness + delta).clamp(0.0, 1.0);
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
            PlayMode::Play => self.play_state.update(current_time),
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
            .with_title("OZtapM")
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
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }

        self.window = Some(window);
        self.start_transition();
        self.renderer = Some(renderer);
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
        println!("controls: M mode/speed, S settings (menu), Esc pause/back, F1 resolution, F11 fullscreen, [ / ] scroll speed, , / . rate, Tab Auto/Play");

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

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        // Frame pacing is measured from the start of this frame, so rendering
        // time is part of the frame budget rather than added on top of it.
        self.last_frame = Some(Instant::now());
        self.update_song_preview();
        self.update_music_duck();
        self.update_intro();
        self.update_delayed_actions();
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

                if self.health.has_failed {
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
                self.failed_time = Some(real_time);
                self.show_results(false);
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
        let results_scene = self.results.as_ref().filter(|results| !results.failed).map(|results| {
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
        let mut hotspots = Vec::new();
        let intro_remaining_before_render = self.intro_remaining();
        let fade_blackout = match (self.pending_start, self.intro_started_at) {
            (Some(t), _) => Some((t.elapsed().as_secs_f32() / 0.3).min(1.0)),
            (None, Some(t)) if t.elapsed().as_secs_f32() < 0.6 => {
                Some(1.0 - t.elapsed().as_secs_f32() / 0.6)
            }
            _ => self.transition_blackout(),
        };

        let Some(renderer) = &mut self.renderer else {
            return;
        };
        renderer.fade = fade_blackout.unwrap_or(0.0);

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
                    renderer.render_layered(results_background.as_ref(), Some(scene), None)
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
                renderer.render_layered(Some(&frame.scene), None, None)
            } else {
                renderer.render_layered(None, None, None)
            }
        } else if self.screen != Screen::Gameplay {
            if let Some(assets) = &self.ui_assets {
                let frame = match self.screen {
                    Screen::MainMenu => ui::build_main_menu(
                        assets,
                        &self.library,
                        self.mode == PlayMode::Auto,
                        self.mods.rate,
                        width as f32,
                        height as f32,
                    ),
                    Screen::SongSelect => ui::build_song_select(
                        assets,
                        &self.library,
                        self.selected_pack,
                        self.selected_difficulty,
                        width as f32,
                        height as f32,
                    ),
                    Screen::Settings => ui::build_settings(
                        assets,
                        &self.settings,
                        width as f32,
                        height as f32,
                    ),
                    Screen::KeyBinds => ui::build_keybinds(
                        assets,
                        &self.settings,
                        self.capturing_key,
                        self.keybind_notice.as_deref(),
                        width as f32,
                        height as f32,
                    ),
                    Screen::ModeSelect => ui::build_mode_select(
                        assets,
                        self.mode == PlayMode::Auto,
                        self.mods.rate,
                        width as f32,
                        height as f32,
                    ),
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
                renderer.render_layered(Some(&frame.scene), None, None)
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
            let gameplay_scene = scene::build_scene(&input);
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

                if pressed {
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape) => {
                            match self.screen {
                                Screen::MainMenu => event_loop.exit(),
                                Screen::SongSelect => {
                                    self.start_transition();
                                    self.go_to_main_menu();
                                }
                                Screen::Settings => {
                                    self.start_transition();
                                    self.go_to_main_menu();
                                }
                                Screen::KeyBinds => {
                                    self.screen = Screen::Settings;
                                    self.start_transition();
                                    self.capturing_key = None;
                                    self.keybind_notice = None;
                                    self.rebuild_ui();
                                }
                                Screen::SkinPrompt => self.finish_skin_prompt(false),
                                Screen::ModeSelect => {
                                    self.screen = self.mode_return_screen;
                                    self.start_transition();
                                    self.rebuild_ui();
                                }
                                Screen::Gameplay => {
                                    if self.results.is_some() || self.failed {
                                        self.go_to_main_menu();
                                    } else if self.paused_time.is_some() {
                                        self.request_resume();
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
                            let index = self.selected_pack.saturating_sub(1);
                            self.handle_ui_action(UiAction::SelectPack(index), event_loop);
                            return;
                        }
                        Key::Named(NamedKey::ArrowDown)
                            if self.screen == Screen::SongSelect =>
                        {
                            let index = (self.selected_pack + 1)
                                .min(self.library.packs.len().saturating_sub(1));
                            self.handle_ui_action(UiAction::SelectPack(index), event_loop);
                            return;
                        }
                        Key::Named(NamedKey::ArrowLeft)
                            if self.screen == Screen::SongSelect =>
                        {
                            let index = self.selected_difficulty.saturating_sub(1);
                            self.handle_ui_action(UiAction::SelectDifficulty(index), event_loop);
                            return;
                        }
                        Key::Named(NamedKey::ArrowRight)
                            if self.screen == Screen::SongSelect =>
                        {
                            let index = self.selected_difficulty + 1;
                            self.handle_ui_action(UiAction::SelectDifficulty(index), event_loop);
                            return;
                        }
                        Key::Named(NamedKey::Tab)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none() =>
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
                        Key::Character(character)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none()
                                && (character.as_str() == "," || character.as_str() == "<") =>
                        {
                            self.change_rate(-0.05);
                        }
                        Key::Character(character)
                            if self.screen == Screen::Gameplay
                                && self.paused_time.is_none()
                                && (character.as_str() == "." || character.as_str() == ">") =>
                        {
                            self.change_rate(0.05);
                        }
                        _ => {}
                    }
                }

                if self.screen != Screen::Gameplay
                    || self.paused_time.is_some()
                    || self.failed
                    || self.results.is_some()
                    || self.mode != PlayMode::Play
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
                    }
                } else if self.manual_pressed[column] {
                    self.manual_pressed[column] = false;
                    self.play_state.release(column as i32, time);
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.handle_dropped_file(path);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x as f32, position.y as f32);
                if self.mouse_down {
                    let (x, y) = self.pointer;
                    let slider = self.ui_hotspots.iter().find(|h| {
                        matches!(h.action, UiAction::BrightnessSet(_))
                            && x >= h.x && x < h.x + h.width && y >= h.y && y < h.y + h.height
                    });
                    if let Some(action) = slider.map(|h| h.action) {
                        if let UiAction::BrightnessSet(step) = action {
                            let change = f32::from(step) * 0.05
                                - self.settings.background_brightness as f32;
                            if change.abs() > 0.01 {
                                self.adjust_background_brightness(change as _);
                            }
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.mouse_down = false,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.mouse_down = true;
                let (x, y) = self.pointer;
                self.click_at(x, y, event_loop);
            }
            WindowEvent::RedrawRequested => self.render_frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            let cap = effective_fps_cap(
                self.settings.fps_cap,
                self.settings.menu_fps_cap,
                self.idle_screen(),
            );
            if let Some(last_frame) = self.last_frame {
                pace_frame(last_frame, cap);
            }
            window.request_redraw();
        }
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
    let mut config = Config::parse()?;
    let mut settings = Settings::load();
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

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let assets = ui::UiAssets::build(&skin, None).unwrap();
        let frame = ui::build_fail_screen(&assets, "test map", 1280.0, 720.0);
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::FailRetry && hotspot.contains(683.0, 401.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::FailBack));
    }

    #[test]
    fn pause_overlay_buttons_cover_the_visible_rows() {
        let skin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../skins/foxy2920");
        let assets = ui::UiAssets::build(&skin, None).unwrap();
        let frame = ui::build_pause(&assets, 0.55, 1280.0, 720.0);
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseResume && hotspot.contains(640.0, 310.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseRetry && hotspot.contains(640.0, 436.0)));
        assert!(frame.hotspots.iter().any(|hotspot| hotspot.action == UiAction::PauseMainMenu && hotspot.contains(640.0, 562.0)));
    }
}
