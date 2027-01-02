//! Native menu, song-select, background, and pause-screen composition.
//!
//! Uses the skin's menu/pause art (`menu-background`, `menu-button-background`,
//! `pause-overlay`, `pause-continue/retry/back`) and the selected beatmap
//! background. Text is the small bitmap font already used by the results
//! screen, so no font dependency or text renderer is introduced.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, Result};
use fontdue::{Font, FontSettings};
use image::{imageops::FilterType, RgbaImage};

use crate::library::Library;
use crate::profiles::{date_label, Profiles, Record, MAX_PROFILES};
use crate::results::{TexImage, Ui};
use crate::scene::Scene;
use crate::screensaver::{Screensaver, LOGO_HEIGHT};
use crate::skin::SkinAtlas;
use crate::{key_code_label, Settings};

#[path = "song_select_ui.rs"]
mod song_select_ui;
#[path = "button_art.rs"]
mod button_art;
pub use song_select_ui::{build_song_browser, add_browser_records, add_browser_profile};

/// Foreground-only opacity; callers keep the background on its own layer.
pub fn fade_scene(scene: &mut Scene, alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    for vertex in &mut scene.colored { vertex.color[3] *= alpha; }
    for vertex in &mut scene.textured { vertex.color[3] *= alpha; }
}

const ATLAS_SIZE: u32 = 2048;
const BASE_WIDTH: f32 = 1366.0;
const BASE_HEIGHT: f32 = 768.0;
const BACKGROUND_MAX_WIDTH: u32 = 1920;
const BACKGROUND_MAX_HEIGHT: u32 = 1080;
const FONT_SOURCE_SIZE: f32 = 40.0;
const FONT_ORIGIN_X: u32 = 0;
const FONT_ORIGIN_Y: u32 = 1810;

#[derive(Clone, Debug)]
struct FontGlyph {
    image: Option<TexImage>,
    xmin: f32,
    ymin: f32,
    width: f32,
    height: f32,
    advance: f32,
}

struct FontAtlas {
    glyphs: HashMap<char, FontGlyph>,
    em: f32,
    ascent: f32,
    line_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    SelectChart(usize, usize),
    FilterKeys(usize),
    ToggleChartPreview,
    FocusSongSearch,
    ToggleMusicControls,
    ToggleSongPause,
    SeekSong(i32),
    SeekSongPercent(u8),
    CheckGithubUpdate,
    ToggleUpscroll,
    PlayGame,
    OpenSettings,
    OpenLibrary,
    LibraryBack,
    ChooseSongsFolder,
    RescanSongs,
    DisconnectSongs,
    Quit,
    SelectPack(usize),
    SelectDifficulty(usize),
    StartSelected,
    BackToMenu,
    PauseResume,
    PauseRetry,
    PauseMainMenu,
    ResultsRetry,
    ResultsBack,
    FailRetry,
    FailBack,
    ScrollSpeedDown,
    ScrollSpeedUp,
    ResolutionPrev,
    ResolutionNext,
    FrameRatePrev,
    FrameRateNext,
    PacingPrev,
    PacingNext,
    MenuFrameRatePrev,
    MenuFrameRateNext,
    ToggleFullscreen,
    OpenKeyBinds,
    SettingsBack,
    KeyBind4(usize),
    KeyBind7(usize),
    ResetKeyBinds,
    KeyBindsBack,
    SkinImportAccept,
    SkinImportCancel,
    OpenModeSelect,
    SetManualPlay,
    SetAutoPlay,
    CycleJudgement,
    RateStepDown,
    RateStepUp,
    RateFineDown,
    BrightnessSet(u8),
    RateFineUp,
    ModeSelectBack,
    BrightnessDown,
    BrightnessUp,
    VolumeSet(u8),
    ChooseWallpaper,
    DefaultWallpaper,
    MusicDown,
    MusicUp,
    EffectsDown,
    EffectsUp,
    BindVolumeUp,
    BindVolumeDown,
    SkinPrev,
    SkinNext,
    OpenProfiles,
    SelectProfile(usize),
    NewProfile,
    RenameProfile,
    ChangeAvatar,
    ProfilesBack,
    ViewRecord(usize),
    WatchReplay,
    PauseInfo,
}

#[derive(Clone, Copy, Debug)]
pub struct Hotspot {
    pub action: UiAction,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Hotspot {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

pub struct UiFrame {
    pub scene: Scene,
    pub hotspots: Vec<Hotspot>,
}

pub struct UiAssets {
    pub atlas: SkinAtlas,
    pub background: TexImage,
    pub white: TexImage,
    pub logo: TexImage,
    pub github: TexImage,
    pub menu_button: Option<TexImage>,
    pub accent_button: TexImage,
    pub pause_overlay: Option<TexImage>,
    pub pause_continue: Option<TexImage>,
    pub pause_retry: Option<TexImage>,
    pub pause_back: Option<TexImage>,
    pub fail_background: Option<TexImage>,
    pub song_preview_image: Option<TexImage>,
    pub active_text: [f32; 4],
    pub inactive_text: [f32; 4],
    pub avatars: Vec<Option<TexImage>>,
    font: FontAtlas,
}

impl UiAssets {
    /// Upload independently of scene construction; card scrolling never needs
    /// a new atlas because cards contain text and stars only.
    pub fn atlas_for_upload(&self) -> SkinAtlas {
        SkinAtlas { width: self.atlas.width, height: self.atlas.height,
            pixels: self.atlas.pixels.clone() }
    }

    /// Build one UI atlas. `background` is the selected beatmap background;
    /// when `None`, the skin's `menu-background` is used for the main menu.
    pub fn build(
        skin_folder: &Path,
        background: Option<&Path>,
        avatar_files: &[Option<std::path::PathBuf>],
    ) -> Result<Self> {
        let bundled = crate::default_skin();
        // Do not fall back to a beatmap background over the skin's own menu
        // background; a missing map background must not replace skin art.
        let background_image = background
            .and_then(|path| load_image(path).ok())
            .or_else(|| {
                load_ui_asset(
                    skin_folder,
                    bundled.as_deref(),
                    &[
                        "menu-background.png",
                        "menu-background.jpg",
                        "menu-background.jpeg",
                    ],
                )
            })
            .ok_or_else(|| anyhow::anyhow!("no menu or beatmap background image available"))?;
        let background_image = fit_background(background_image);

        // The game's own button art, the same whichever skin is active.
        let menu_button = Some(
            image::load_from_memory(include_bytes!("../assets/button.png"))?.to_rgba8(),
        );
        let accent_button = supplied_button_image()?;
        let pause_overlay = load_ui_asset(
            skin_folder,
            bundled.as_deref(),
            &["pause-overlay.png", "pause-overlay@2x.png"],
        )
        .map(|image| fit_ui_box(image, 960, 600));
        let pause_continue = load_ui_asset(skin_folder, bundled.as_deref(), &["pause-continue.png"])
            .map(|image| fit_ui_box(image, 384, 128));
        let pause_retry = load_ui_asset(skin_folder, bundled.as_deref(), &["pause-retry.png"])
            .map(|image| fit_ui_box(image, 384, 128));
        let pause_back = load_ui_asset(skin_folder, bundled.as_deref(), &["pause-back.png"])
            .map(|image| fit_ui_box(image, 384, 128));
        // Fail backgrounds come from the active skin; fall back to the
        // bundled skin's fail art when a skin doesn't provide its own.
        let fail_background = load_ui_asset(
            skin_folder,
            bundled.as_deref(),
            &[
                "fail-background.png",
                "fail-background.jpg",
                "fail-background.jpeg",
            ],
        )
        .map(|image| fit_ui_box(image, 704, 316));
        let song_preview_image = load_ui_asset(
            skin_folder,
            bundled.as_deref(),
            &[
                "songselect-background.png",
                "pause-overlay.png",
            ],
        )
        .map(|image| fit_ui_box(image, 256, 144));

        let mut atlas = AtlasBuilder::new(ATLAS_SIZE, ATLAS_SIZE);
        let background_image_region = atlas
            .place(&background_image, 0, 0)
            .ok_or_else(|| anyhow::anyhow!("background image does not fit the UI atlas"))?;
        let menu_button_region = menu_button
            .as_ref()
            .and_then(|image| atlas.place(image, 0, 1680));
        let accent_button_region = atlas.place(&accent_button, 340, 1680)
            .ok_or_else(|| anyhow!("accent button does not fit the UI atlas"))?;
        let pause_overlay_region = pause_overlay
            .as_ref()
            .and_then(|image| atlas.place(image, 0, BACKGROUND_MAX_HEIGHT));
        let pause_continue_region = pause_continue
            .as_ref()
            .and_then(|image| atlas.place(image, 960, BACKGROUND_MAX_HEIGHT));
        let pause_retry_region = pause_retry
            .as_ref()
            .and_then(|image| atlas.place(image, 960, BACKGROUND_MAX_HEIGHT + 128));
        let pause_back_region = pause_back
            .as_ref()
            .and_then(|image| atlas.place(image, 960, BACKGROUND_MAX_HEIGHT + 256));
        let fail_background_region = fail_background
            .as_ref()
            .and_then(|image| atlas.place(image, 1344, BACKGROUND_MAX_HEIGHT));
        let song_preview_image_region = song_preview_image
            .as_ref()
            .and_then(|image| atlas.place(image, 1344, BACKGROUND_MAX_HEIGHT + 320));

        let logo_image = image::load_from_memory(include_bytes!("../assets/logo.png"))?.to_rgba8();
        let logo_region = atlas
            .place(&logo_image, 964, 1470)
            .ok_or_else(|| anyhow::anyhow!("logo does not fit the UI atlas"))?;

        let white_image = RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]));
        let white_region = atlas
            .place(&white_image, 1924, 0)
            .ok_or_else(|| anyhow::anyhow!("white swatch does not fit the UI atlas"))?;
        let github_image = image::load_from_memory(include_bytes!("../assets/github.png"))?.to_rgba8();
        let github_image = image::imageops::resize(&github_image, 64, 64, FilterType::Lanczos3);
        let github_region = atlas.place(&github_image, 1924, 800)
            .ok_or_else(|| anyhow!("GitHub mark does not fit the UI atlas"))?;
        let font = build_font_atlas(&mut atlas)?;
        // Profile pictures share the free column right of the background.
        let avatars = avatar_files
            .iter()
            .take(MAX_PROFILES)
            .enumerate()
            .map(|(index, file)| {
                let image = load_image(file.as_deref()?).ok()?;
                let image = fit_ui_box(image, 128, 128);
                atlas.place(&image, 1920, 8 + index as u32 * 130)
            })
            .collect();

        let (active_text, inactive_text) = load_song_select_colours(skin_folder);
        Ok(Self {
            atlas: SkinAtlas {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                pixels: atlas.pixels,
            },
            background: background_image_region,
            white: white_region,
            logo: logo_region,
            github: github_region,
            menu_button: menu_button_region,
            accent_button: accent_button_region,
            pause_overlay: pause_overlay_region,
            pause_continue: pause_continue_region,
            pause_retry: pause_retry_region,
            pause_back: pause_back_region,
            fail_background: fail_background_region,
            song_preview_image: song_preview_image_region,
            avatars,
            active_text,
            inactive_text,
            font,
        })
    }
}

fn build_font_atlas(atlas: &mut AtlasBuilder) -> Result<FontAtlas> {
    let font = Font::from_bytes(
        include_bytes!("../assets/fonts/DejaVuSans.ttf").as_slice(),
        FontSettings::default(),
    )
    .map_err(|error| anyhow!("parse bundled UI font: {error}"))?;
    let line = font
        .horizontal_line_metrics(FONT_SOURCE_SIZE)
        .ok_or_else(|| anyhow!("bundled UI font has no horizontal metrics"))?;

    let mut glyphs = HashMap::new();
    let mut cursor_x = FONT_ORIGIN_X;
    let mut cursor_y = FONT_ORIGIN_Y;
    let mut row_height = 0u32;

    for code in 32u32..=126 {
        let character = char::from_u32(code).expect("ASCII code point");
        let (metrics, bitmap) = font.rasterize(character, FONT_SOURCE_SIZE);
        let image = if metrics.width > 0 && metrics.height > 0 {
            let width = metrics.width as u32;
            let height = metrics.height as u32;
            let image = RgbaImage::from_fn(width, height, |x, y| {
                let coverage = bitmap[(y * width + x) as usize];
                image::Rgba([255, 255, 255, coverage])
            });

            if cursor_x + width > ATLAS_SIZE {
                cursor_x = FONT_ORIGIN_X;
                cursor_y += row_height + 1;
                row_height = 0;
            }
            if cursor_y + height > ATLAS_SIZE {
                return Err(anyhow!("font atlas ran out of room"));
            }

            let region = atlas.place(&image, cursor_x, cursor_y).ok_or_else(|| {
                anyhow!("font glyph {character:?} does not fit the UI atlas")
            })?;
            cursor_x += width + 1;
            row_height = row_height.max(height);
            Some(region)
        } else {
            None
        };

        glyphs.insert(
            character,
            FontGlyph {
                image,
                xmin: metrics.xmin as f32,
                ymin: metrics.ymin as f32,
                width: metrics.width as f32,
                height: metrics.height as f32,
                advance: metrics.advance_width,
            },
        );
    }

    Ok(FontAtlas {
        glyphs,
        em: FONT_SOURCE_SIZE,
        ascent: line.ascent,
        line_height: line.new_line_size.max(line.ascent - line.descent),
    })
}

fn text_width(assets: &UiAssets, text: &str, size: f32) -> f32 {
    let scale = size / assets.font.em;
    text.chars()
        .filter(|character| *character != '\n')
        .map(|character| {
            assets
                .font
                .glyphs
                .get(&character)
                .or_else(|| assets.font.glyphs.get(&'?'))
                .map(|glyph| glyph.advance * scale)
                .unwrap_or(0.0)
        })
        .sum()
}

fn draw_text(
    ui: &mut Ui,
    assets: &UiAssets,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    color: [f32; 4],
) {
    let scale = size / assets.font.em;
    let mut cursor_x = x;
    let mut baseline = y + assets.font.ascent * scale;

    for character in text.chars() {
        if character == '\n' {
            cursor_x = x;
            baseline += assets.font.line_height * scale;
            continue;
        }
        let Some(glyph) = assets
            .font
            .glyphs
            .get(&character)
            .or_else(|| assets.font.glyphs.get(&'?'))
        else {
            continue;
        };
        if let Some(image) = &glyph.image {
            let glyph_x = cursor_x + glyph.xmin * scale;
            let glyph_y = baseline - (glyph.ymin + glyph.height) * scale;
            ui.image_rect(
                image,
                glyph_x,
                glyph_y,
                glyph.width * scale,
                glyph.height * scale,
                color,
            );
        }
        cursor_x += glyph.advance * scale;
    }
}

fn draw_text_centered(
    ui: &mut Ui,
    assets: &UiAssets,
    text: &str,
    center_x: f32,
    y: f32,
    size: f32,
    color: [f32; 4],
) {
    let width = text_width(assets, text, size);
    draw_text(ui, assets, text, center_x - width * 0.5, y, size, color);
}

fn fit_text_size(assets: &UiAssets, text: &str, max_width: f32, max_height: f32) -> f32 {
    let width_at_one = text_width(assets, text, 1.0).max(0.001);
    let height_at_one = (assets.font.line_height / assets.font.em).max(0.001);
    (max_width / width_at_one)
        .min(max_height / height_at_one)
        .max(8.0)
}

pub fn build_main_menu(
    assets: &UiAssets,
    library: &Library,
    _auto_play: bool,
    _rate: f64,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.55]);

    // Match the reference's open centre: branding in the upper-right,
    // primary navigation down the left, and a smaller exit below it.
    // The avatar/name/clock block is composed separately in the upper-left.
    let logo_height = 196.0;
    let logo_width = logo_height * assets.logo.width / assets.logo.height;
    ui.image_rect(
        &assets.logo,
        BASE_WIDTH - 72.0 - logo_width,
        80.0,
        logo_width,
        logo_height,
        [1.0; 4],
    );
    let mut hotspots = Vec::new();
    let play = (40.0, 360.0, 360.0, 80.0);
    draw_menu_button(
        &mut ui,
        assets,
        play.0,
        play.1,
        play.2,
        play.3,
        "PLAY",
        true,
    );
    hotspots.push(hotspot(&ui, UiAction::PlayGame, play));

    let settings = (40.0, 476.0, 360.0, 80.0);
    draw_menu_button(
        &mut ui,
        assets,
        settings.0,
        settings.1,
        settings.2,
        settings.3,
        "SETTINGS",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::OpenSettings, settings));

    let quit = (40.0, 652.0, 220.0, 56.0);
    draw_menu_button(
        &mut ui,
        assets,
        quit.0,
        quit.1,
        quit.2,
        quit.3,
        "EXIT",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::Quit, quit));

    draw_text(
        &mut ui,
        assets,
        &format!(
            "{} SONGS LOADED   -   DROP .OSZ / .OSK TO ADD   -   S SETTINGS   -   M MODE",
            library.packs.len()
        ),
        40.0,
        278.0,
        16.0,
        [0.75, 0.78, 0.84, 1.0],
    );
    let version = format!("VERSION {VERSION}  /  {}", crate::updater::installed_version());
    draw_text(&mut ui, assets, &version, 14.0, 740.0, 16.0, [1.0, 1.0, 1.0, 0.85]);
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

#[cfg(test)]
mod main_menu_layout_tests {
    use super::*;

    #[test]
    fn supplied_art_is_embedded_verbatim_cropped_and_has_its_own_safe_atlas_slot() {
        use sha2::{Digest, Sha256};
        assert_eq!(format!("{:x}", Sha256::digest(button_art::PNG)),
            "13d774ce4d02cc6d377f3a6a45d8dca5727347694f7f6946b10a96f8f37f3bea");
        let image = supplied_button_image().unwrap();
        assert_eq!(image.dimensions(), (286, 126));
        assert_eq!(image.get_pixel(0, 0)[3], 0, "rounded corners stay transparent");
        let center = image.get_pixel(143, 63);
        assert_eq!(center[3], 255);
        assert!(center[2] > center[1] && center[1] > center[0], "original deep blue is retained");
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let a = assets.accent_button.uv;
        let mut others = vec![&assets.background, &assets.white, &assets.logo, &assets.github];
        others.extend([assets.menu_button.as_ref(), assets.pause_overlay.as_ref(),
            assets.pause_continue.as_ref(), assets.pause_retry.as_ref(), assets.pause_back.as_ref(),
            assets.fail_background.as_ref(), assets.song_preview_image.as_ref()].into_iter().flatten());
        others.extend(assets.font.glyphs.values().filter_map(|glyph| glyph.image.as_ref()));
        for other in others {
            let b = other.uv;
            assert!(!(a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]), "atlas artwork overlaps");
        }
    }

    #[test]
    fn supplied_art_is_for_dense_settings_and_transport_not_primary_navigation_or_song_cards() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let library = Library::load_bundled();
        let mut browser = crate::song_select::Browser::default();
        let selected = browser.rebuild(&library, (0, 0)).unwrap();
        browser.transport = true;
        let accent = assets.accent_button.uv;
        let main = build_main_menu(&assets, &library, false, 1.0, 1366.0, 768.0);
        let transport = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, 1366.0, 768.0);
        let settings = build_settings(&assets, &crate::Settings::default(), 1366.0, 768.0);
        let keybinds = build_keybinds(&assets, &crate::Settings::default(), None, None, 1366.0, 768.0);
        for (frame, count, area) in [
            (main, 0, (0.0, 0.0, 1366.0, 768.0)),
            (transport, 45, (752.0, 120.0, 590.0, 94.0)),
            (settings, 144, (0.0, 76.0, 1366.0, 620.0)),
            (keybinds, 108, (80.0, 110.0, 1206.0, 522.0)),
        ] {
            let quads: Vec<_> = frame.scene.textured.chunks_exact(6).filter(|quad| quad.iter().all(|v|
                v.uv[0] >= accent[0] && v.uv[0] <= accent[2]
                && v.uv[1] >= accent[1] && v.uv[1] <= accent[3])).collect();
            assert_eq!(quads.len(), count, "nine-sliced secondary controls only");
            for quad in quads {
                let (x, y, w, h) = area;
                assert!(quad.iter().all(|v| {
                    let px = (v.position[0] + 1.0) * 1366.0 * 0.5;
                    let py = (1.0 - v.position[1]) * 768.0 * 0.5;
                    px >= x - 0.01 && px <= x + w + 0.01 && py >= y - 0.01 && py <= y + h + 0.01
                }));
            }
        }
    }

    #[test]
    fn reference_menu_placement_scales_without_hiding_existing_controls() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let profiles = Profiles::load(None, "");
        let overlaps = |a: &Hotspot, b: &Hotspot| {
            a.x < b.x + b.width && a.x + a.width > b.x
                && a.y < b.y + b.height && a.y + a.height > b.y
        };
        for (width, height) in [
            (1366.0, 768.0), (1280.0, 720.0), (1920.0, 1080.0),
            (2560.0, 1080.0), (1024.0, 768.0), (640.0, 480.0),
        ] {
            let mut frame = build_main_menu(&assets, &Library::default(), false, 1.0, width, height);
            // Test the complete menu composition, not just its base buttons.
            add_main_menu_profile(&mut frame, &assets, &profiles, width, height);
            add_update_button(&mut frame, &assets, "CHECK FOR UPDATES", false, width, height);
            assert_eq!(frame.hotspots.len(), 5);
            assert!(!frame.hotspots.iter().any(|h| h.action == UiAction::OpenModeSelect));
            let transform = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, None);
            for (action, rect) in [
                (UiAction::PlayGame, (40.0, 360.0, 360.0, 80.0)),
                (UiAction::OpenSettings, (40.0, 476.0, 360.0, 80.0)),
                (UiAction::Quit, (40.0, 652.0, 220.0, 56.0)),
                (UiAction::OpenProfiles, (40.0, 30.0, 360.0, 100.0)),
            ] {
                let hit = frame.hotspots.iter().find(|hit| hit.action == action).unwrap();
                let expected = transform.window_rect(rect.0, rect.1, rect.2, rect.3);
                for (actual, expected) in [
                    (hit.x, expected.0), (hit.y, expected.1),
                    (hit.width, expected.2), (hit.height, expected.3),
                ] { assert!((actual - expected).abs() < 0.01, "{action:?}"); }
            }
            for (index, hit) in frame.hotspots.iter().enumerate() {
                assert!(hit.x >= 0.0 && hit.y >= 0.0
                    && hit.x + hit.width <= width && hit.y + hit.height <= height);
                assert_eq!(frame.hotspots.iter().filter(|other|
                    other.contains(hit.x + hit.width * 0.5, hit.y + hit.height * 0.5)).count(), 1);
                for other in &frame.hotspots[index + 1..] {
                    assert!(!overlaps(hit, other), "{:?} overlaps {:?}", hit.action, other.action);
                }
            }
            // Inspect the actual logo quad: upper-right, undistorted, with
            // no clickable control covering it.
            let uv = assets.logo.uv;
            let quad = frame.scene.textured.chunks_exact(6).find(|quad|
                quad[0].uv == [uv[0], uv[1]] && quad[2].uv == [uv[2], uv[3]]).unwrap();
            let x = (quad[0].position[0] + 1.0) * width * 0.5;
            let y = (1.0 - quad[0].position[1]) * height * 0.5;
            let right = (quad[2].position[0] + 1.0) * width * 0.5;
            let bottom = (1.0 - quad[2].position[1]) * height * 0.5;
            // Reuse the rectangle helper only; this is never added as a hotspot.
            let logo = Hotspot { action: UiAction::PlayGame, x, y, width: right - x, height: bottom - y };
            assert!(x > width * 0.65 && y < height * 0.3 && right <= width && bottom <= height);
            assert!((logo.width / logo.height - assets.logo.width / assets.logo.height).abs() < 0.001);
            for hit in &frame.hotspots { assert!(!overlaps(&logo, hit), "logo overlaps {:?}", hit.action); }
            let github = frame.hotspots.iter().find(|hit| hit.action == UiAction::CheckGithubUpdate).unwrap();
            assert!(github.x > width * 0.9 && github.y > height * 0.9);
        }
    }

    #[test]
    fn profile_clock_updates_its_text_and_song_select_keeps_its_original_chip() {
        assert_eq!(format_local_clock(0, 0, 0), "LOCAL 00:00:00");
        assert_eq!(format_local_clock(9, 5, 7), "LOCAL 09:05:07");
        assert_eq!(format_local_clock(23, 59, 59), "LOCAL 23:59:59");
        #[cfg(windows)] {
            let label = local_clock_label();
            let parts: Vec<u16> = label.strip_prefix("LOCAL ").unwrap().split(':')
                .map(|value| value.parse().unwrap()).collect();
            assert_eq!(parts.len(), 3);
            assert!(parts[0] < 24 && parts[1] < 60 && parts[2] < 60);
        }
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let profiles = Profiles::load(None, "");
        let empty = || UiFrame {
            scene: Scene { colored: Vec::new(), textured: Vec::new() }, hotspots: Vec::new(),
        };
        let mut first = empty();
        let mut second = empty();
        draw_main_menu_profile(&mut first, &assets, &profiles, &format_local_clock(23, 59, 59), 1366.0, 768.0);
        draw_main_menu_profile(&mut second, &assets, &profiles, &format_local_clock(0, 0, 0), 1366.0, 768.0);
        assert!(first.scene.textured.len() != second.scene.textured.len()
            || first.scene.textured.iter().zip(&second.scene.textured)
                .any(|(a, b)| a.uv != b.uv || a.position != b.position));
        assert!(text_width(&assets, "LOCAL 23:59:59", 20.0) <= 242.0);
        for frame in [&first, &second] {
            assert_eq!(frame.hotspots.len(), 1);
            let hit = &frame.hotspots[0];
            assert_eq!(hit.action, UiAction::OpenProfiles);
            assert!((hit.x, hit.y, hit.width, hit.height) == (40.0, 30.0, 360.0, 100.0));
            for vertex in &frame.scene.textured {
                let x = (vertex.position[0] + 1.0) * 1366.0 * 0.5;
                let y = (1.0 - vertex.position[1]) * 768.0 * 0.5;
                assert!(x >= hit.x - 0.01 && y >= hit.y - 0.01
                    && x <= hit.x + hit.width + 0.01 && y <= hit.y + hit.height + 0.01);
            }
        }
        let mut song_select_chip = empty();
        add_profile_chip(&mut song_select_chip, &assets, &profiles, 1366.0, 768.0);
        let hit = &song_select_chip.hotspots[0];
        assert_eq!(hit.action, UiAction::OpenProfiles);
        assert_eq!((hit.x, hit.y, hit.width, hit.height), (1112.0, 10.0, 244.0, 56.0));
    }
}

/// Screen-edge anchoring keeps this in the actual bottom-right corner even
/// when the main menu itself is letterboxed on an ultrawide window.
pub fn add_update_button(
    frame: &mut UiFrame,
    assets: &UiAssets,
    status: &str,
    busy: bool,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, width, height, Some(assets.white.uv));
    let scale = (height / BASE_HEIGHT).max(0.25);
    let size = 44.0 * scale;
    let margin = 14.0 * scale;
    let area = (width - size - margin, height - size - margin, size, size);
    ui.rect(area.0 - 2.0 * scale, area.1 - 2.0 * scale, size + 4.0 * scale, size + 4.0 * scale, [1.0, 1.0, 1.0, 0.6]);
    ui.image_rect(&assets.github, area.0, area.1, size, size, [1.0, 1.0, 1.0, if busy { 0.55 } else { 1.0 }]);
    let font_size = 13.0 * scale;
    let label_width = text_width(assets, status, font_size);
    let label_x = area.0 - 12.0 * scale - label_width;
    ui.rect(label_x - 6.0 * scale, area.1 + 8.0 * scale, label_width + 12.0 * scale, 28.0 * scale, [0.0, 0.0, 0.0, 0.75]);
    draw_text(&mut ui, assets, status, label_x, area.1 + 14.0 * scale, font_size, [1.0; 4]);
    if !busy {
        frame.hotspots.push(hotspot(&ui, UiAction::CheckGithubUpdate, area));
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

pub fn build_song_select(
    assets: &UiAssets,
    library: &Library,
    selected_pack: usize,
    selected_difficulty: usize,
    scroll: (Option<usize>, Option<usize>),
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.45]);

    let mut hotspots = Vec::new();
    ui.rect(24.0, 76.0, 380.0, 610.0, [0.0, 0.0, 0.0, 0.55]);
    draw_text(
        &mut ui,
        assets,
        &format!("SONGS  ({}/{})", selected_pack + 1, library.packs.len().max(1)),
        40.0,
        86.0,
        24.0,
        assets.active_text,
    );
    let visible_packs = LIST_ROWS;
    let first_pack = first_row(scroll.0, selected_pack, library.packs.len());
    draw_scrollbar(&mut ui, 396.0, 116.0, 542.0, first_pack, library.packs.len());
    for visible_index in 0..visible_packs.min(library.packs.len()) {
        let index = first_pack + visible_index;
        let Some(pack) = library.packs.get(index) else {
            continue;
        };
        let y = 116.0 + visible_index as f32 * 112.0;
        let selected = index == selected_pack;
        let tint = if selected {
            [0.58, 0.78, 1.0, 1.0]
        } else {
            [0.78, 0.78, 0.82, 1.0]
        };
        draw_panel_background(&mut ui, assets, 38.0, y, 354.0, 94.0, tint, selected);
        let title = clean_text(&pack.title, 60);
        let artist = clean_text(&pack.artist, 46);
        draw_text(
            &mut ui,
            assets,
            &title,
            52.0,
            y + 11.0,
            fit_text_size(assets, &title, 326.0, 27.0).min(24.0),
            if selected {
                assets.active_text
            } else {
                assets.inactive_text
            },
        );
        draw_text(
            &mut ui,
            assets,
            &artist,
            52.0,
            y + 48.0,
            fit_text_size(assets, &artist, 326.0, 22.0).min(19.0),
            [0.68, 0.70, 0.76, 1.0],
        );
        hotspots.push(hotspot(
            &ui,
            UiAction::SelectPack(index),
            (38.0, y, 354.0, 94.0),
        ));
    }

    ui.rect(962.0, 76.0, 380.0, 610.0, [0.0, 0.0, 0.0, 0.58]);
    if let Some(pack) = library.packs.get(selected_pack) {
        let title = clean_text(&pack.title, 60);
        draw_text(
            &mut ui,
            assets,
            &title,
            978.0,
            86.0,
            fit_text_size(assets, &title, 348.0, 31.0).min(29.0),
            assets.active_text,
        );
        let artist = clean_text(&pack.artist, 60);
        draw_text(
            &mut ui,
            assets,
            &artist,
            978.0,
            124.0,
            fit_text_size(assets, &artist, 348.0, 23.0).min(21.0),
            assets.inactive_text,
        );
        draw_text(
            &mut ui,
            assets,
            &format!(
                "DIFFICULTIES  ({}/{})",
                selected_difficulty + 1,
                pack.difficulties.len().max(1)
            ),
            978.0,
            156.0,
            18.0,
            assets.active_text,
        );

        let visible_difficulties = LIST_ROWS;
        let total = pack.difficulties.len();
        let first_difficulty = first_row(scroll.1, selected_difficulty, total);
        draw_scrollbar(&mut ui, 1333.0, 178.0, 175.0, first_difficulty, total);
        for visible_index in 0..visible_difficulties.min(pack.difficulties.len()) {
            let index = first_difficulty + visible_index;
            let Some(difficulty) = pack.difficulties.get(index) else {
                continue;
            };
            let y = 178.0 + visible_index as f32 * 36.0;
            let selected = index == selected_difficulty;
            let tint = if selected {
                [0.58, 0.78, 1.0, 1.0]
            } else {
                [0.72, 0.72, 0.76, 0.85]
            };
            draw_panel_background(&mut ui, assets, 976.0, y, 352.0, 31.0, tint, selected);
            let version = truncate_text(&difficulty.version, 24);
            draw_text(
                &mut ui,
                assets,
                &version,
                988.0,
                y + 5.0,
                fit_text_size(assets, &version, 180.0, 20.0).min(16.0),
                if selected {
                    assets.active_text
                } else {
                    assets.inactive_text
                },
            );
            if let Some(stars) = difficulty.stars {
                draw_star_chip(&mut ui, assets, stars, 1174.0, y + 5.0);
            } else {
                // Unknown is not zero stars. The rating is filled on first play.
                ui.rect(1174.0, y + 5.0, 52.0, 21.0, [0.25, 0.28, 0.32, 1.0]);
                draw_text(&mut ui, assets, "SR --", 1178.0, y + 8.0, 12.0, [1.0; 4]);
            }
            let od_label = format!("OD {:.1}", difficulty.overall_difficulty);
            draw_text(
                &mut ui,
                assets,
                &od_label,
                1232.0,
                y + 6.0,
                14.0,
                if selected {
                    assets.active_text
                } else {
                    assets.inactive_text
                },
            );
            hotspots.push(hotspot(
                &ui,
                UiAction::SelectDifficulty(index),
                (976.0, y, 352.0, 31.0),
            ));
        }

        if let Some(difficulty) = pack.difficulties.get(selected_difficulty) {
            if let Some(preview) = &assets.song_preview_image {
                ui.image_rect(preview, 982.0, 364.0, 330.0, 104.0, [1.0, 1.0, 1.0, 0.62]);
            }
            ui.rect(974.0, 476.0, 356.0, 94.0, [0.0, 0.0, 0.0, 0.78]);
            draw_text(
                &mut ui,
                assets,
                "MAP DETAILS",
                986.0,
                480.0,
                13.0,
                assets.active_text,
            );
            let bpm = difficulty
                .bpm
                .map(|bpm| format!("{bpm:.0}"))
                .unwrap_or_else(|| "--".to_owned());
            draw_text(
                &mut ui,
                assets,
                &format!(
                    "OD {:.1}  BPM {}  {}K",
                    difficulty.overall_difficulty, bpm, difficulty.keys
                ),
                986.0,
                498.0,
                17.0,
                [1.0; 4],
            );
            draw_text(
                &mut ui,
                assets,
                &format!(
                    "LEN {}  OBJ {}",
                    format_length(difficulty.length_ms),
                    format_count(difficulty.object_count)
                ),
                986.0,
                520.0,
                17.0,
                [1.0; 4],
            );
            let creator = clean_text(&difficulty.creator, 32);
            let creator = if creator.is_empty() {
                "UNKNOWN".to_owned()
            } else {
                creator
            };
            let creator_label = format!("MAPPED BY {creator}");
            draw_text(
                &mut ui,
                assets,
                &creator_label,
                986.0,
                539.0,
                fit_text_size(assets, &creator_label, 330.0, 17.0).min(14.0),
                [0.80, 0.84, 0.92, 1.0],
            );
            let version = truncate_text(&difficulty.version, 42);
            draw_text(
                &mut ui,
                assets,
                &version,
                986.0,
                556.0,
                fit_text_size(assets, &version, 330.0, 17.0).min(14.0),
                [0.72, 0.76, 0.84, 1.0],
            );
            draw_text(
                &mut ui,
                assets,
                "CLICK A SONG TO PREVIEW",
                978.0,
                690.0,
                13.0,
                [0.74, 0.78, 0.86, 1.0],
            );
        }
    }

    let play = (982.0, 574.0, 170.0, 48.0);
    draw_menu_button(
        &mut ui,
        assets,
        play.0,
        play.1,
        play.2,
        play.3,
        "PLAY",
        true,
    );
    hotspots.push(hotspot(&ui, UiAction::StartSelected, play));
    let back = (1160.0, 574.0, 170.0, 48.0);
    draw_menu_button(
        &mut ui,
        assets,
        back.0,
        back.1,
        back.2,
        back.3,
        "BACK",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::BackToMenu, back));
    let mode = (982.0, 630.0, 348.0, 46.0);
    draw_menu_button(
        &mut ui,
        assets,
        mode.0,
        mode.1,
        mode.2,
        mode.3,
        "MODE / SPEED",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::OpenModeSelect, mode));

    draw_text(
        &mut ui,
        assets,
        "UP/DOWN SONG   LEFT/RIGHT DIFFICULTY   ENTER PLAY   ESC BACK",
        412.0,
        704.0,
        15.0,
        [0.75, 0.78, 0.84, 1.0],
    );
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_library_settings(
    assets: &UiAssets,
    songs: Option<&Path>,
    status: &str,
    progress: Option<&crate::library_source::ScanProgress>,
    replay_storage_available: bool,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.72]);
    draw_text_centered(&mut ui, assets, "BEATMAP LIBRARY", 683.0, 30.0, 48.0, assets.active_text);
    let path = songs.map(display_source_path).unwrap_or_else(|| "Not connected".into());
    let storage = if replay_storage_available {
        "Replays: OZtap DATA/Profiles beside oztapm.exe. Keep that folder AND secret.bin."
    } else {
        "Replay saving unavailable. Move OZtapM to a writable folder, then restart."
    };
    for (line, y) in [
        ("Link osu!stable's Songs folder (or its install folder). Only native mania charts appear.", 130.0),
        ("No song, audio or background copies. The selected folder is read-only to OZtapM.", 174.0),
        ("osu!lazer's managed storage is not a Songs folder; export maps to use those.", 218.0),
        (path.as_str(), 264.0),
        (status, 466.0),
        ("Same chart content = same ID, even after moving, renaming or re-downloading.", 510.0),
        ("Revised charts stay separate. No website connection or osu! account is required.", 550.0),
        (storage, 590.0),
    ] {
        draw_text_centered(&mut ui, assets, &truncate_text(line, 108), 683.0, y, 22.0, assets.active_text);
    }
    if let Some(progress) = progress {
        draw_text_centered(&mut ui, assets, &progress.headline(), 683.0, 298.0, 20.0, assets.active_text);
        ui.rect(133.0, 332.0, 1100.0, 12.0, [0.12, 0.14, 0.18, 0.95]);
        let color = if progress.phase == crate::library_source::ScanPhase::Failed {
            [0.85, 0.27, 0.22, 1.0]
        } else { [0.30, 0.80, 0.62, 1.0] };
        if let Some(fraction) = progress.fraction() {
            ui.rect(133.0, 332.0, 1100.0 * fraction, 12.0, color);
        } else {
            // An activity indicator, not a fake percentage, during discovery.
            let offset = (progress.elapsed().as_secs_f32() * 220.0) % 900.0;
            ui.rect(133.0 + offset, 332.0, 200.0, 12.0, color);
        }
        draw_text_centered(&mut ui, assets, &truncate_text(&progress.detail(), 126),
            683.0, 352.0, 17.0, assets.active_text);
    } else {
        draw_text_centered(&mut ui, assets, "Maps are linked, never transferred. They appear in SONG SELECT.",
            683.0, 316.0, 21.0, assets.active_text);
    }
    let mut hotspots = Vec::new();
    for (action, label, x, w) in [
        (UiAction::ChooseSongsFolder, "CHOOSE FOLDER", 120.0, 390.0),
        (UiAction::RescanSongs, "RESCAN", 550.0, 280.0),
        (UiAction::DisconnectSongs, "DISCONNECT", 870.0, 360.0),
    ] {
        let area = (x, 380.0, w, 64.0);
        let running = progress.is_some_and(|p| p.running());
        let label = if action == UiAction::RescanSongs && running { "SCANNING..." } else { label };
        draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, false);
        if (action == UiAction::ChooseSongsFolder || songs.is_some())
            && !(action == UiAction::RescanSongs && running) {
            hotspots.push(hotspot(&ui, action, area));
        }
    }
    let browse = (233.0, 672.0, 400.0, 64.0);
    draw_menu_button(&mut ui, assets, browse.0, browse.1, browse.2, browse.3, "SONG SELECT", false);
    hotspots.push(hotspot(&ui, UiAction::PlayGame, browse));
    let back = (733.0, 672.0, 400.0, 64.0);
    draw_menu_button(&mut ui, assets, back.0, back.1, back.2, back.3, "BACK", false);
    hotspots.push(hotspot(&ui, UiAction::LibraryBack, back));
    UiFrame { scene: ui.into_scene(), hotspots }
}

fn display_source_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") { format!(r"\\{unc}") }
    else { text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned() }
}

#[cfg(test)]
mod source_path_tests {
    use super::*;
    #[test]
    fn hide_windows_verbatim_prefix_for_display_only() {
        assert_eq!(display_source_path(Path::new(r"\\?\C:\osu!\Songs")), r"C:\osu!\Songs");
        assert_eq!(display_source_path(Path::new(r"\\?\UNC\server\share\Songs")), r"\\server\share\Songs");
        assert_eq!(display_source_path(Path::new(r"C:\osu!\Songs")), r"C:\osu!\Songs");
    }
}

pub fn build_settings(
    assets: &UiAssets,
    settings: &Settings,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.62]);
    draw_text_centered(
        &mut ui,
        assets,
        "SETTINGS",
        683.0,
        20.0,
        50.0,
        assets.active_text,
    );

    let mut hotspots = Vec::new();
    let row_y = [90.0, 156.0, 222.0, 288.0, 354.0, 420.0, 486.0];

    // Scroll speed.
    draw_label(&mut ui, assets, "SCROLL SPEED", row_y[0]);
    draw_stepper(
        &mut ui,
        assets,
        row_y[0],
        &format!("{:.1}", settings.scroll_speed),
        &mut hotspots,
        UiAction::ScrollSpeedDown,
        UiAction::ScrollSpeedUp,
    );

    // Key binds.
    draw_label(&mut ui, assets, "KEY BINDS", row_y[1]);
    let key_binds = (560.0, row_y[1], 372.0, 64.0);
    draw_accent_button(
        &mut ui,
        assets,
        key_binds.0,
        key_binds.1,
        key_binds.2,
        key_binds.3,
        "EDIT KEY BINDS",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::OpenKeyBinds, key_binds));

    // Resolution.
    draw_label(&mut ui, assets, "RESOLUTION", row_y[2]);
    draw_stepper(
        &mut ui,
        assets,
        row_y[2],
        &format!("{} X {}", settings.resolution.0, settings.resolution.1),
        &mut hotspots,
        UiAction::ResolutionPrev,
        UiAction::ResolutionNext,
    );

    // Frame-rate cap.
    draw_label(&mut ui, assets, "FRAME CAP", row_y[3]);
    let frame_label = if settings.fps_cap == 0 {
        "UNLIMITED".to_owned()
    } else {
        format!("{} FPS", settings.fps_cap)
    };
    draw_stepper(
        &mut ui,
        assets,
        row_y[3],
        &frame_label,
        &mut hotspots,
        UiAction::FrameRatePrev,
        UiAction::FrameRateNext,
    );

    // Presentation pacing.
    draw_label(&mut ui, assets, "PACING", row_y[4]);
    draw_stepper(
        &mut ui,
        assets,
        row_y[4],
        settings.pacing.label(),
        &mut hotspots,
        UiAction::PacingPrev,
        UiAction::PacingNext,
    );

    // Separate idle/menu cap.
    draw_label(&mut ui, assets, "MENU CAP", row_y[5]);
    let menu_label = if settings.menu_fps_cap == 0 {
        "OFF".to_owned()
    } else {
        format!("{} FPS", settings.menu_fps_cap)
    };
    draw_stepper(
        &mut ui,
        assets,
        row_y[5],
        &menu_label,
        &mut hotspots,
        UiAction::MenuFrameRatePrev,
        UiAction::MenuFrameRateNext,
    );

    // Display mode.
    draw_label(&mut ui, assets, "DISPLAY", row_y[6]);
    let display = (560.0, row_y[6], 372.0, 64.0);
    draw_accent_button(
        &mut ui,
        assets,
        display.0,
        display.1,
        display.2,
        display.3,
        if settings.fullscreen {
            "FULLSCREEN"
        } else {
            "WINDOWED"
        },
        settings.fullscreen,
    );
    hotspots.push(hotspot(&ui, UiAction::ToggleFullscreen, display));

    // Menu wallpaper: the skin's own, or any picture from the PC.
    let custom = settings.wallpaper.is_some();
    draw_label(&mut ui, assets, "WALLPAPER", 552.0);
    let choose = (560.0, 552.0, 372.0, 64.0);
    let choose_label = if custom { "CUSTOM - CHANGE" } else { "CHOOSE FROM PC" };
    draw_accent_button(&mut ui, assets, choose.0, choose.1, choose.2, choose.3, choose_label, custom);
    hotspots.push(hotspot(&ui, UiAction::ChooseWallpaper, choose));
    let reset = (944.0, 552.0, 220.0, 64.0);
    draw_accent_button(&mut ui, assets, reset.0, reset.1, reset.2, reset.3, "DEFAULT", !custom);
    hotspots.push(hotspot(&ui, UiAction::DefaultWallpaper, reset));

    let library = (20.0, 632.0, 400.0, 64.0);
    draw_accent_button(&mut ui, assets, library.0, library.1, library.2, library.3, "BEATMAP LIBRARY", false);
    hotspots.push(hotspot(&ui, UiAction::OpenLibrary, library));

    let back = (483.0, 632.0, 400.0, 68.0);
    draw_menu_button(
        &mut ui,
        assets,
        back.0,
        back.1,
        back.2,
        back.3,
        "BACK",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::SettingsBack, back));

    let direction = (964.0, 632.0, 382.0, 64.0);
    draw_accent_button(
        &mut ui, assets, direction.0, direction.1, direction.2, direction.3,
        if settings.upscroll { "UPSCROLL: ON" } else { "UPSCROLL: OFF" },
        settings.upscroll,
    );
    hotspots.push(hotspot(&ui, UiAction::ToggleUpscroll, direction));

    draw_text_centered(
        &mut ui,
        assets,
        "CLICK ARROWS TO ADJUST   -   ESC BACK",
        683.0,
        712.0,
        15.0,
        [0.75, 0.78, 0.84, 1.0],
    );
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_mode_select(
    assets: &UiAssets,
    auto_play: bool,
    rate: f64,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.82]);
    draw_text_centered(
        &mut ui,
        assets,
        "MODE / SPEED",
        683.0,
        50.0,
        48.0,
        assets.active_text,
    );
    ui.rect(200.0, 160.0, 966.0, 400.0, [0.02, 0.02, 0.03, 0.62]);

    let mut hotspots = Vec::new();
    draw_label(&mut ui, assets, "PLAY MODE", 210.0);
    let manual = (520.0, 214.0, 196.0, 72.0);
    draw_menu_button(
        &mut ui,
        assets,
        manual.0,
        manual.1,
        manual.2,
        manual.3,
        "MANUAL",
        !auto_play,
    );
    hotspots.push(hotspot(&ui, UiAction::SetManualPlay, manual));
    let automatic = (736.0, 214.0, 196.0, 72.0);
    draw_menu_button(
        &mut ui,
        assets,
        automatic.0,
        automatic.1,
        automatic.2,
        automatic.3,
        "AUTO",
        auto_play,
    );
    hotspots.push(hotspot(&ui, UiAction::SetAutoPlay, automatic));
    // A solid bar marks the selected mode.
    let selected = if auto_play { automatic } else { manual };
    ui.rect(selected.0, selected.1 + selected.3, selected.2, 6.0, [1.0, 0.4, 0.65, 1.0]);
    draw_text_centered(
        &mut ui,
        assets,
        "MANUAL USES YOUR KEY BINDS. AUTO PLAYS EVERY NOTE FOR YOU.",
        683.0,
        300.0,
        17.0,
        [0.78, 0.82, 0.90, 1.0],
    );

    draw_label(&mut ui, assets, "SPEED", 350.0);
    draw_stepper(
        &mut ui,
        assets,
        350.0,
        &rate_label(rate),
        &mut hotspots,
        UiAction::RateStepDown,
        UiAction::RateStepUp,
    );
    draw_text_centered(
        &mut ui,
        assets,
        "< > PRESETS   -   -.05 +.05 MANUAL SPEED   -   SLOW: HT 0.75X   -   NORMAL: 1.00X   -   FAST: DT 1.50X",
        683.0,
        438.0,
        17.0,
        [0.78, 0.82, 0.90, 1.0],
    );

    for (label, x, action) in [("-.05", 440.0, UiAction::RateFineDown), ("+.05", 952.0, UiAction::RateFineUp)] {
        let rect = (x, 350.0, 100.0, 64.0);
        draw_accent_button(&mut ui, assets, rect.0, rect.1, rect.2, rect.3, label, false);
        hotspots.push(hotspot(&ui, action, rect));
    }

    let back = (483.0, 598.0, 400.0, 72.0);
    draw_menu_button(
        &mut ui,
        assets,
        back.0,
        back.1,
        back.2,
        back.3,
        "BACK",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::ModeSelectBack, back));

    draw_text_centered(
        &mut ui,
        assets,
        "MODE AND SPEED ARE SAVED FOR THE NEXT SONG",
        683.0,
        712.0,
        15.0,
        [0.75, 0.78, 0.84, 1.0],
    );
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

fn format_length(ms: u64) -> String {
    if ms == 0 {
        return "--:--".to_owned();
    }
    let total_seconds = ms / 1000;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

fn format_count(count: usize) -> String {
    let digits = count.to_string();
    let mut formatted = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(character);
    }
    formatted
}

fn rate_label(rate: f64) -> String {
    let name = if rate < 0.999 {
        if (rate - 0.75).abs() < 0.001 {
            "HT"
        } else {
            "SLOW"
        }
    } else if rate > 1.001 {
        if (rate - 1.5).abs() < 0.001 {
            "DT"
        } else {
            "FAST"
        }
    } else {
        "NORMAL"
    };
    format!("{rate:.2}X {name}")
}

pub fn build_keybinds(
    assets: &UiAssets,
    settings: &Settings,
    capturing: Option<(usize, usize)>,
    notice: Option<&str>,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.62]);
    draw_text_centered(
        &mut ui,
        assets,
        "KEY BINDS",
        683.0,
        28.0,
        48.0,
        assets.active_text,
    );

    let mut hotspots = Vec::new();
    ui.rect(80.0, 110.0, 1206.0, 150.0, [0.0, 0.0, 0.0, 0.5]);
    draw_text(&mut ui, assets, "4K", 100.0, 122.0, 26.0, assets.active_text);
    for (column, key) in settings.keybinds_4k.iter().enumerate() {
        let x = 241.0 + column as f32 * 228.0;
        let rect = (x, 155.0, 200.0, 84.0);
        let selected = capturing == Some((0, column));
        draw_accent_button(
            &mut ui,
            assets,
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            &key_code_label(*key),
            selected,
        );
        hotspots.push(hotspot(&ui, UiAction::KeyBind4(column), rect));
    }

    ui.rect(80.0, 280.0, 1206.0, 170.0, [0.0, 0.0, 0.0, 0.5]);
    draw_text(&mut ui, assets, "7K", 100.0, 292.0, 26.0, assets.active_text);
    for (column, key) in settings.keybinds_7k.iter().enumerate() {
        let x = 139.0 + column as f32 * 158.0;
        let rect = (x, 325.0, 140.0, 84.0);
        let selected = capturing == Some((1, column));
        draw_accent_button(
            &mut ui,
            assets,
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            &key_code_label(*key),
            selected,
        );
        hotspots.push(hotspot(&ui, UiAction::KeyBind7(column), rect));
    }

    let instruction = if let Some((layout, column)) = capturing {
        format!(
            "PRESS A KEY FOR {} COLUMN {}   -   ESC CANCELS",
            if layout == 0 { "4K" } else { "7K" },
            column + 1
        )
    } else if let Some(notice) = notice {
        notice.to_owned()
    } else {
        "CLICK A KEY TO REBIND IT".to_owned()
    };
    draw_text_centered(
        &mut ui,
        assets,
        &instruction,
        683.0,
        492.0,
        22.0,
        if capturing.is_some() {
            [1.0, 0.82, 0.35, 1.0]
        } else {
            [0.82, 0.85, 0.92, 1.0]
        },
    );

    let reset = (300.0, 560.0, 350.0, 72.0);
    draw_accent_button(
        &mut ui,
        assets,
        reset.0,
        reset.1,
        reset.2,
        reset.3,
        "RESET DEFAULT",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::ResetKeyBinds, reset));
    let back = (716.0, 560.0, 350.0, 72.0);
    draw_menu_button(
        &mut ui,
        assets,
        back.0,
        back.1,
        back.2,
        back.3,
        "BACK",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::KeyBindsBack, back));

    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_skin_prompt(
    assets: &UiAssets,
    skin_name: &str,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.68]);
    draw_text_centered(
        &mut ui,
        assets,
        "ADD SKIN?",
        683.0,
        150.0,
        48.0,
        assets.active_text,
    );
    ui.rect(250.0, 230.0, 866.0, 250.0, [0.02, 0.02, 0.03, 0.72]);

    let name = clean_text(skin_name, 64);
    draw_text_centered(
        &mut ui,
        assets,
        &format!("Add \"{name}\"?"),
        683.0,
        286.0,
        30.0,
        [1.0; 4],
    );
    draw_text_centered(
        &mut ui,
        assets,
        "The .osk will be imported into OZtapM and switched to immediately.",
        683.0,
        356.0,
        20.0,
        [0.82, 0.85, 0.92, 1.0],
    );

    let mut hotspots = Vec::new();
    let add = (360.0, 560.0, 300.0, 76.0);
    draw_menu_button(
        &mut ui,
        assets,
        add.0,
        add.1,
        add.2,
        add.3,
        "ADD SKIN",
        true,
    );
    hotspots.push(hotspot(&ui, UiAction::SkinImportAccept, add));
    let cancel = (706.0, 560.0, 300.0, 76.0);
    draw_menu_button(
        &mut ui,
        assets,
        cancel.0,
        cancel.1,
        cancel.2,
        cancel.3,
        "CANCEL",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::SkinImportCancel, cancel));

    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_pause(
    assets: &UiAssets,
    brightness: f64,
    volume: f64,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.75]);
    if let Some(overlay) = &assets.pause_overlay {
        // Preserve the overlay's aspect ratio while covering the reference
        // screen (the source art can be 16:9 or wider than 16:9).
        let aspect = overlay.width.max(1.0) / overlay.height.max(1.0);
        let box_aspect = BASE_WIDTH / BASE_HEIGHT;
        let mut x = 0.0;
        let mut y = 0.0;
        let mut width = BASE_WIDTH;
        let mut height = BASE_HEIGHT;
        if aspect > box_aspect {
            height = BASE_WIDTH / aspect;
            y = (BASE_HEIGHT - height) * 0.5;
        } else if aspect < box_aspect {
            width = BASE_HEIGHT * aspect;
            x = (BASE_WIDTH - width) * 0.5;
        }
        ui.image_rect(overlay, x, y, width, height, [1.0; 4]);
    }

    let mut hotspots = Vec::new();
    let rows = [
        (
            UiAction::PauseResume,
            286.0,
            &assets.pause_continue,
            "RESUME",
        ),
        (UiAction::PauseRetry, 412.0, &assets.pause_retry, "RETRY"),
        (
            UiAction::PauseMainMenu,
            538.0,
            &assets.pause_back,
            "MAIN MENU",
        ),
    ];
    let button_width = 380.0;
    let button_height = 90.0;
    let button_x = (BASE_WIDTH - button_width) * 0.5;
    for (action, y, image, label) in rows {
        if let Some(image) = image {
            ui.image_rect(image, button_x, y, button_width, button_height, [1.0; 4]);
        } else {
            draw_menu_button(
                &mut ui,
                assets,
                button_x,
                y,
                button_width,
                button_height,
                label,
                action == UiAction::PauseResume,
            );
        }
        let area = (button_x - 100.0, y - 8.0, button_width + 200.0, button_height + 16.0);
        hotspots.push(hotspot(&ui, action, area));
    }

    // Volume and brightness sit in the bottom-right corner so they are
    // available without turning the pause menu into another full-size page.
    draw_slider(&mut ui, assets, &mut hotspots, 710.0, "VOLUME", volume, UiAction::VolumeSet);
    draw_slider(
        &mut ui,
        assets,
        &mut hotspots,
        1030.0,
        "BRIGHTNESS",
        brightness,
        UiAction::BrightnessSet,
    );

    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_fail_screen(
    assets: &UiAssets,
    label: &str,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    if let Some(fail_background) = &assets.fail_background {
        // The skin's fail art is authored for a 16:9 frame. Stretch it to
        // cover so no black pillarbox bars appear on standard windows.
        ui.image_rect(fail_background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
        ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.35]);
    } else {
        let background = &assets.background;
        ui.image_rect(background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.72, 0.72, 0.72, 1.0]);
        ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.62]);
    }

    draw_text_centered(
        &mut ui,
        assets,
        "FAILED",
        683.0,
        170.0,
        68.0,
        [1.0, 0.30, 0.32, 1.0],
    );
    let label = clean_text(label, 76);
    draw_text_centered(
        &mut ui,
        assets,
        &label,
        683.0,
        258.0,
        fit_text_size(assets, &label, 900.0, 22.0).min(22.0),
        [0.88, 0.90, 0.96, 1.0],
    );

    let retry = (483.0, 360.0, 400.0, 82.0);
    draw_menu_button(
        &mut ui,
        assets,
        retry.0,
        retry.1,
        retry.2,
        retry.3,
        "RETRY",
        true,
    );
    let back = (483.0, 462.0, 400.0, 82.0);
    draw_menu_button(
        &mut ui,
        assets,
        back.0,
        back.1,
        back.2,
        back.3,
        "BACK TO MENU",
        false,
    );

    let hotspots = vec![
        hotspot(&ui, UiAction::FailRetry, retry),
        hotspot(&ui, UiAction::FailBack, back),
    ];
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_intro_overlay(
    assets: &UiAssets,
    remaining_ms: f64,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.32]);
    draw_text_centered(
        &mut ui,
        assets,
        "GET READY",
        683.0,
        300.0,
        30.0,
        [0.88, 0.90, 0.96, 1.0],
    );
    let countdown = ((remaining_ms / 1000.0).ceil() as u32).max(1);
    draw_text_centered(
        &mut ui,
        assets,
        &countdown.to_string(),
        683.0,
        350.0,
        96.0,
        [1.0; 4],
    );
    UiFrame {
        scene: ui.into_scene(),
        hotspots: Vec::new(),
    }
}

pub fn build_fade_scene(
    assets: &UiAssets,
    alpha: f32,
    width: f32,
    height: f32,
) -> Scene {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    ui.rect(
        0.0,
        0.0,
        BASE_WIDTH,
        BASE_HEIGHT,
        [0.0, 0.0, 0.0, alpha.clamp(0.0, 1.0)],
    );
    ui.into_scene()
}

pub fn build_gameplay_background(
    assets: &UiAssets,
    brightness: f64,
    width: f32,
    height: f32,
) -> Scene {
    let mut ui = Ui::new(
        width,
        height,
        BASE_WIDTH,
        BASE_HEIGHT,
        Some(assets.white.uv),
    );
    let brightness = brightness.clamp(0.0, 1.0) as f32;
    ui.image_rect(
        &assets.background,
        0.0,
        0.0,
        BASE_WIDTH,
        BASE_HEIGHT,
        [brightness, brightness, brightness, 1.0],
    );
    ui.into_scene()
}

fn draw_slider(
    ui: &mut Ui,
    assets: &UiAssets,
    hotspots: &mut Vec<Hotspot>,
    x: f32,
    label: &str,
    value: f64,
    action: fn(u8) -> UiAction,
) {
    ui.rect(x, 680.0, 310.0, 70.0, [0.0, 0.0, 0.0, 0.72]);
    draw_text(ui, assets, label, x + 12.0, 686.0, 15.0, [0.82, 0.86, 0.94, 1.0]);
    let percent = format!("{:.0}%", value * 100.0);
    draw_text_centered(ui, assets, &percent, x + 217.0, 686.0, 18.0, [1.0; 4]);
    // Click or drag along the track.
    let filled = 260.0 * value.clamp(0.0, 1.0) as f32;
    ui.rect(x + 20.0, 726.0, 260.0, 6.0, [1.0, 1.0, 1.0, 0.25]);
    ui.rect(x + 20.0, 726.0, filled, 6.0, [1.0, 0.4, 0.65, 1.0]);
    ui.rect(x + 14.0 + filled, 716.0, 12.0, 26.0, [1.0; 4]);
    for step in 0..=100u8 {
        let area = (x + 20.0 + 2.6 * f32::from(step) - 1.3, 712.0, 2.6, 36.0);
        hotspots.push(hotspot(ui, action(step), area));
    }
}

/// The logo alone, for the idle screensaver.
pub fn build_bouncing_logo(
    assets: &UiAssets,
    saver: &mut Screensaver,
    width: f32,
    height: f32,
) -> Scene {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let logo_width = LOGO_HEIGHT * assets.logo.width / assets.logo.height;
    saver.update(BASE_WIDTH - logo_width, BASE_HEIGHT - LOGO_HEIGHT);
    ui.image_rect(&assets.logo, saver.x, saver.y, logo_width, LOGO_HEIGHT, saver.colour());
    ui.into_scene()
}

fn draw_avatar(
    ui: &mut Ui,
    assets: &UiAssets,
    profiles: &Profiles,
    index: usize,
    x: f32,
    y: f32,
    size: f32,
) {
    if let Some(Some(image)) = assets.avatars.get(index) {
        ui.image_rect(image, x, y, size, size, [1.0; 4]);
        return;
    }
    // No picture yet: the initial on a coloured square.
    ui.rect(x, y, size, size, [0.35, 0.45, 0.75, 0.95]);
    let initial: String = profiles.list[index]
        .name
        .chars()
        .take(1)
        .collect::<String>()
        .to_uppercase();
    draw_text_centered(ui, assets, &initial, x + size * 0.5, y + size * 0.2, size * 0.5, [1.0; 4]);
}

/// The account chip in the very top-right corner.
pub fn add_profile_chip(
    frame: &mut UiFrame,
    assets: &UiAssets,
    profiles: &Profiles,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (1112.0, 10.0, 244.0, 56.0);
    ui.rect(area.0, area.1, area.2, area.3, [0.0, 0.0, 0.0, 0.65]);
    draw_avatar(&mut ui, assets, profiles, profiles.active, 1118.0, 14.0, 48.0);
    let name = clean_text(&profiles.current().name, 16);
    let size = fit_text_size(assets, &name, 178.0, 30.0).min(20.0);
    draw_text(&mut ui, assets, &name, 1176.0, 26.0, size, [1.0; 4]);
    frame.hotspots.push(hotspot(&ui, UiAction::OpenProfiles, area));
    frame.scene.textured.extend(ui.into_scene().textured);
}

/// Main-menu-only account layout from the reference. Keep song select's compact
/// top-right chip unchanged. Called each frame so the clock never needs an atlas
/// rebuild, disk access, timer worker or saved-profile mutation to keep ticking.
pub fn add_main_menu_profile(
    frame: &mut UiFrame,
    assets: &UiAssets,
    profiles: &Profiles,
    width: f32,
    height: f32,
) {
    draw_main_menu_profile(frame, assets, profiles, &local_clock_label(), width, height);
}

fn draw_main_menu_profile(
    frame: &mut UiFrame,
    assets: &UiAssets,
    profiles: &Profiles,
    clock: &str,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (40.0, 30.0, 360.0, 100.0);
    ui.rect(area.0, area.1, area.2, area.3, [0.0, 0.0, 0.0, 0.65]);
    draw_avatar(&mut ui, assets, profiles, profiles.active, 48.0, 38.0, 84.0);
    let name = clean_text(&profiles.current().name, 24);
    let size = fit_text_size(assets, &name, 242.0, 32.0).min(26.0);
    draw_text(&mut ui, assets, &name, 146.0, 44.0, size, [1.0; 4]);
    draw_text(&mut ui, assets, clock, 146.0, 88.0, 20.0, assets.active_text);
    // Avatar, name and clock all keep the existing profile-switch action.
    frame.hotspots.push(hotspot(&ui, UiAction::OpenProfiles, area));
    frame.scene.textured.extend(ui.into_scene().textured);
}

fn format_local_clock(hour: u16, minute: u16, second: u16) -> String {
    format!("LOCAL {hour:02}:{minute:02}:{second:02}")
}

#[cfg(windows)]
fn local_clock_label() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    // Foundation is already enabled. Declare just this kernel32 API rather than
    // changing Cargo dependencies/features for a Rust-only pending update.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SYSTEMTIME);
    }
    let mut time = SYSTEMTIME::default();
    // SAFETY: GetLocalTime writes one SYSTEMTIME to this valid aligned pointer;
    // it retains no reference. Windows applies the configured time zone/DST.
    unsafe { GetLocalTime(&mut time); }
    format_local_clock(time.wHour, time.wMinute, time.wSecond)
}

#[cfg(not(windows))]
fn local_clock_label() -> String {
    // Do not silently label UTC as local time on non-Windows builds.
    "LOCAL --:--:--".into()
}

pub const RECORD_ROWS: usize = 7;

/// The translucent play history in the middle of song select.
pub fn add_record_history(
    frame: &mut UiFrame,
    assets: &UiAssets,
    profiles: &Profiles,
    records: &[(usize, Record)],
    scroll: usize,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.rect(428.0, 150.0, 510.0, 520.0, [0.0, 0.0, 0.0, 0.38]);
    let title = format!("YOUR PLAYS  ({})", records.len());
    draw_text(&mut ui, assets, &title, 444.0, 162.0, 22.0, assets.active_text);
    if records.is_empty() {
        draw_text_centered(&mut ui, assets, "NO PLAYS ON THIS MAP YET", 683.0, 390.0, 18.0, [0.75, 0.78, 0.84, 1.0]);
    }
    for (row, (index, (owner, record))) in
        records.iter().enumerate().skip(scroll).take(RECORD_ROWS).enumerate()
    {
        let area = (440.0, 200.0 + row as f32 * 66.0, 486.0, 60.0);
        ui.rect(area.0, area.1, area.2, area.3, [1.0, 1.0, 1.0, 0.12]);
        draw_avatar(&mut ui, assets, profiles, *owner, area.0 + 6.0, area.1 + 6.0, 48.0);
        let name = clean_text(&profiles.list[*owner].name, 16);
        draw_text(&mut ui, assets, &name, 502.0, area.1 + 8.0, 18.0, [1.0; 4]);
        let mut date = date_label(record.time);
        if !record.mods.is_empty() {
            date.push_str("  ");
            date.push_str(&record.mods);
        }
        if record.failed {
            date.push_str("  FAILED");
        }
        draw_text(&mut ui, assets, &date, 502.0, area.1 + 34.0, 14.0, [0.72, 0.76, 0.84, 1.0]);
        let score = format!("{:07}", record.score);
        draw_text(&mut ui, assets, &score, 718.0, area.1 + 8.0, 20.0, [1.0; 4]);
        let detail = format!("{:.2}%  {}X", record.accuracy * 100.0, record.combo);
        draw_text(&mut ui, assets, &detail, 718.0, area.1 + 36.0, 13.0, [0.8, 0.84, 0.92, 1.0]);
        draw_text_centered(&mut ui, assets, &record.rank, 894.0, area.1 + 12.0, 30.0, [1.0, 0.82, 0.3, 1.0]);
        frame.hotspots.push(hotspot(&ui, UiAction::ViewRecord(index), area));
    }
    if records.len() > RECORD_ROWS {
        draw_text(&mut ui, assets, "SCROLL FOR MORE", 444.0, 672.0, 12.0, [0.75, 0.78, 0.84, 1.0]);
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

pub fn build_profiles(
    assets: &UiAssets,
    profiles: &Profiles,
    typing: Option<&str>,
    width: f32,
    height: f32,
) -> UiFrame {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.image_rect(&assets.background, 0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [1.0; 4]);
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.66]);
    draw_text_centered(&mut ui, assets, "LOCAL ACCOUNTS", 683.0, 28.0, 44.0, assets.active_text);
    let mut hotspots = Vec::new();
    for (index, profile) in profiles.list.iter().enumerate() {
        let area = (433.0, 110.0 + index as f32 * 70.0, 500.0, 62.0);
        let selected = index == profiles.active;
        let alpha = if selected { 0.32 } else { 0.1 };
        ui.rect(area.0, area.1, area.2, area.3, [0.6, 0.8, 1.0, alpha]);
        draw_avatar(&mut ui, assets, profiles, index, 440.0, area.1 + 5.0, 52.0);
        let label = format!("{}   -   {} PLAYS", clean_text(&profile.name, 16), profile.records.len());
        draw_text(&mut ui, assets, &label, 506.0, area.1 + 20.0, 20.0, [1.0; 4]);
        hotspots.push(hotspot(&ui, UiAction::SelectProfile(index), area));
    }
    if let Some(name) = typing {
        ui.rect(433.0, 540.0, 500.0, 62.0, [0.0, 0.0, 0.0, 0.85]);
        let text = format!("NAME: {name}_");
        draw_text_centered(&mut ui, assets, &text, 683.0, 556.0, 24.0, [1.0; 4]);
        draw_text_centered(&mut ui, assets, "ENTER TO SAVE   -   ESC TO CANCEL", 683.0, 610.0, 15.0, [0.75, 0.78, 0.84, 1.0]);
    }
    let buttons = [
        (UiAction::NewProfile, "NEW ACCOUNT", 190.0),
        (UiAction::RenameProfile, "RENAME", 443.0),
        (UiAction::ChangeAvatar, "CHANGE PICTURE", 696.0),
        (UiAction::ProfilesBack, "BACK", 949.0),
    ];
    for (action, label, x) in buttons {
        let area = (x, 650.0, 230.0, 60.0);
        draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, false);
        hotspots.push(hotspot(&ui, action, area));
    }
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

/// The skin picker on the right of the settings screen.
pub fn add_skin_picker(
    frame: &mut UiFrame,
    assets: &UiAssets,
    current: &str,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    draw_text_centered(&mut ui, assets, "SKIN", 1155.0, 100.0, 24.0, assets.active_text);
    let name = clean_text(current, 28);
    ui.rect(964.0, 222.0, 382.0, 52.0, [0.0, 0.0, 0.0, 0.6]);
    let size = fit_text_size(assets, &name, 362.0, 30.0).min(20.0);
    draw_text_centered(&mut ui, assets, &name, 1155.0, 236.0, size, [1.0; 4]);
    for (action, label, x) in [(UiAction::SkinPrev, "<", 1050.0), (UiAction::SkinNext, ">", 1188.0)] {
        let area = (x, 146.0, 72.0, 64.0);
        draw_accent_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, false);
        frame.hotspots.push(hotspot(&ui, action, area));
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

/// Music and menu-sound levels, and the two volume keys, under the skin picker.
pub fn add_volume_controls(
    frame: &mut UiFrame,
    assets: &UiAssets,
    settings: &Settings,
    capturing: Option<bool>,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let rows = [
        ("MUSIC VOLUME", settings.volume, UiAction::MusicDown, UiAction::MusicUp, 290.0),
        ("MENU SOUNDS + THEME", settings.effects_volume, UiAction::EffectsDown, UiAction::EffectsUp, 370.0),
    ];
    for (title, value, down, up, y) in rows {
        draw_text_centered(&mut ui, assets, title, 1155.0, y, 18.0, assets.active_text);
        ui.rect(1038.0, y + 24.0, 234.0, 46.0, [0.0, 0.0, 0.0, 0.6]);
        let percent = format!("{:.0}%", value * 100.0);
        draw_text_centered(&mut ui, assets, &percent, 1155.0, y + 36.0, 20.0, [1.0; 4]);
        for (action, label, x) in [(down, "<", 964.0), (up, ">", 1282.0)] {
            let area = (x, y + 24.0, 64.0, 46.0);
            draw_accent_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, false);
            frame.hotspots.push(hotspot(&ui, action, area));
        }
    }
    draw_text_centered(&mut ui, assets, "MUSIC VOLUME KEYS", 1155.0, 450.0, 18.0, assets.active_text);
    let keys = [
        (true, "UP", settings.volume_up_key, UiAction::BindVolumeUp, 964.0),
        (false, "DOWN", settings.volume_down_key, UiAction::BindVolumeDown, 1160.0),
    ];
    for (up, name, key, action, x) in keys {
        let waiting = capturing == Some(up);
        let label = if waiting {
            "PRESS A KEY".to_owned()
        } else {
            let shown = match key {
                winit::keyboard::KeyCode::Equal => "+".to_owned(),
                other => crate::key_code_label(other),
            };
            format!("{name}: {shown}")
        };
        let area = (x, 476.0, 186.0, 52.0);
        draw_accent_button(&mut ui, assets, area.0, area.1, area.2, area.3, &label, waiting);
        frame.hotspots.push(hotspot(&ui, action, area));
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

/// The F3 input test panel in the top-left corner.
pub fn build_input_test(assets: &UiAssets, lines: &[String], width: f32, height: f32) -> Scene {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.rect(8.0, 8.0, 420.0, 16.0 + 26.0 * lines.len() as f32, [0.0, 0.0, 0.0, 0.85]);
    for (row, line) in lines.iter().enumerate() {
        draw_text(&mut ui, assets, line, 20.0, 16.0 + 26.0 * row as f32, 18.0, [1.0; 4]);
    }
    ui.into_scene()
}

/// A short note at the top of a menu after the volume keys are pressed.
pub fn build_volume_toast(assets: &UiAssets, volume: f64, width: f32, height: f32) -> Scene {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.rect(24.0, 708.0, 240.0, 46.0, [0.0, 0.0, 0.0, 0.85]);
    let text = format!("MUSIC  {:.0}%", volume * 100.0);
    draw_text_centered(&mut ui, assets, &text, 144.0, 719.0, 22.0, [1.0; 4]);
    ui.into_scene()
}

/// Difficulty colour: green, blue, orange, red, purple, then near-black purple.
fn star_colour(stars: f64) -> [f32; 4] {
    const STOPS: [(f32, [f32; 3]); 10] = [
        (0.0, [0.55, 0.80, 0.55]),
        (1.0, [0.22, 0.66, 0.26]),
        (2.0, [0.18, 0.62, 0.30]),
        (3.0, [0.13, 0.45, 0.90]),
        (3.8, [0.12, 0.40, 0.85]),
        (4.0, [0.95, 0.52, 0.08]),
        (4.5, [0.92, 0.46, 0.06]),
        (5.5, [0.85, 0.18, 0.28]),
        (7.0, [0.55, 0.18, 0.72]),
        (10.0, [0.16, 0.03, 0.27]),
    ];
    let stars = stars as f32;
    let mut colour = STOPS[STOPS.len() - 1].1;
    for pair in STOPS.windows(2) {
        let ((low, from), (high, to)) = (pair[0], pair[1]);
        if stars <= high {
            let t = ((stars - low) / (high - low)).clamp(0.0, 1.0);
            colour = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
            break;
        }
    }
    [colour[0], colour[1], colour[2], 1.0]
}

/// A small coloured tag with a star and the rating.
fn draw_star_chip(ui: &mut Ui, assets: &UiAssets, stars: f64, x: f32, y: f32) {
    ui.rect(x, y, 52.0, 21.0, star_colour(stars));
    // A five-pointed star filled with thin rows (the font has no star glyph).
    let (cx, cy) = (x + 10.0, y + 11.0);
    let points: [(f32, f32); 10] = std::array::from_fn(|i| {
        let angle = i as f32 * std::f32::consts::PI / 5.0;
        let radius = if i % 2 == 0 { 7.5 } else { 3.2 };
        (cx + radius * angle.sin(), cy - radius * angle.cos())
    });
    for row in 0..30 {
        let line = cy - 7.5 + row as f32 * 0.5 + 0.25;
        let mut crossings: Vec<f32> = (0..10)
            .filter_map(|i| {
                let (ax, ay) = points[i];
                let (bx, by) = points[(i + 1) % 10];
                ((ay <= line) != (by <= line))
                    .then(|| ax + (line - ay) / (by - ay) * (bx - ax))
            })
            .collect();
        crossings.sort_by(f32::total_cmp);
        for span in crossings.chunks_exact(2) {
            ui.rect(span[0], line - 0.25, span[1] - span[0], 0.5, [1.0; 4]);
        }
    }
    let label = format!("{stars:.1}");
    draw_text(ui, assets, &label, x + 21.0, y + 3.0, 13.0, [1.0; 4]);
}

/// The judgement strictness button on the mode screen.
pub fn add_judgement_button(
    frame: &mut UiFrame,
    assets: &UiAssets,
    judgement: u8,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    draw_label(&mut ui, assets, "JUDGEMENT", 490.0);
    let area = (560.0, 490.0, 372.0, 64.0);
    let label = ["NORMAL (LAZER)", "HARD ROCK", "STRICT"][usize::from(judgement.min(2))];
    draw_accent_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, judgement > 0);
    let note = [
        "SAME TIMING AS OSU!LAZER",
        "WINDOWS 1.4X TIGHTER, LIKE LAZER HARD ROCK",
        "HARD ROCK, AND LONG NOTE RELEASES ARE JUDGED AS TIGHTLY AS PRESSES",
    ][usize::from(judgement.min(2))];
    draw_text_centered(&mut ui, assets, note, 683.0, 566.0, 14.0, [0.78, 0.82, 0.90, 1.0]);
    frame.hotspots.push(hotspot(&ui, UiAction::CycleJudgement, area));
    frame.scene.textured.extend(ui.into_scene().textured);
}

pub const VERSION: &str = "1.0 ALPHA";
pub const LIST_ROWS: usize = 5;

/// The first visible row of a list: where it was scrolled to, else around the
/// selected entry.
pub fn first_row(scroll: Option<usize>, selected: usize, total: usize) -> usize {
    scroll
        .unwrap_or_else(|| selected.saturating_sub(2))
        .min(total.saturating_sub(LIST_ROWS))
}

fn draw_scrollbar(ui: &mut Ui, x: f32, y: f32, height: f32, first: usize, total: usize) {
    if total <= LIST_ROWS {
        return;
    }
    let thumb = height * LIST_ROWS as f32 / total as f32;
    let top = y + (height - thumb) * first as f32 / (total - LIST_ROWS) as f32;
    ui.rect(x, y, 4.0, height, [1.0, 1.0, 1.0, 0.18]);
    ui.rect(x, top, 4.0, thumb, [1.0, 1.0, 1.0, 0.85]);
}

/// Stretch the button art to any size while its corners keep their shape.
fn draw_framed(
    ui: &mut Ui,
    image: &TexImage,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    tint: [f32; 4],
) {
    const SOURCE_EDGE: f32 = 18.0;
    let edge = SOURCE_EDGE.min(width * 0.4).min(height * 0.4);
    let [u0, v0, u1, v1] = image.uv;
    let du = (u1 - u0) * SOURCE_EDGE / image.width;
    let dv = (v1 - v0) * SOURCE_EDGE / image.height;
    let columns = [(x, edge, u0, u0 + du), (x + edge, width - 2.0 * edge, u0 + du, u1 - du), (x + width - edge, edge, u1 - du, u1)];
    let rows = [(y, edge, v0, v0 + dv), (y + edge, height - 2.0 * edge, v0 + dv, v1 - dv), (y + height - edge, edge, v1 - dv, v1)];
    for (top, tall, va, vb) in rows {
        for (left, wide, ua, ub) in columns {
            let piece = TexImage {
                uv: [ua, va, ub, vb],
                width: wide,
                height: tall,
            };
            ui.image_rect(&piece, left, top, wide, tall, tint);
        }
    }
}

/// A tag at the bottom of the screen while a replay runs.
pub fn build_tag(assets: &UiAssets, text: &str, width: f32, height: f32) -> Scene {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    ui.rect(1202.0, 714.0, 150.0, 40.0, [0.0, 0.0, 0.0, 0.8]);
    draw_text_centered(&mut ui, assets, text, 1277.0, 723.0, 20.0, [1.0, 0.45, 0.65, 1.0]);
    ui.into_scene()
}

/// The button on the results screen that plays the replay.
pub fn build_replay_button(assets: &UiAssets, width: f32, height: f32) -> UiFrame {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (533.0, 690.0, 300.0, 62.0);
    draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, "WATCH REPLAY", false);
    let hotspots = vec![hotspot(&ui, UiAction::WatchReplay, area)];
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

/// Three dots in the bottom-right corner that open the pause details.
pub fn add_pause_info(
    frame: &mut UiFrame,
    assets: &UiAssets,
    pauses: Option<(u32, f64)>,
    open: bool,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (1292.0, 722.0, 64.0, 36.0);
    ui.rect(area.0, area.1, area.2, area.3, [0.0, 0.0, 0.0, 0.75]);
    // A paused play gets amber dots, so it shows without opening them.
    let colour = match pauses {
        Some((count, _)) if count > 0 => [1.0, 0.75, 0.2, 1.0],
        _ => [1.0; 4],
    };
    for dot in 0..3 {
        ui.rect(1306.0 + dot as f32 * 15.0, 737.0, 6.0, 6.0, colour);
    }
    frame.hotspots.push(hotspot(&ui, UiAction::PauseInfo, area));
    if open {
        let text = match pauses {
            None => "PAUSES WERE NOT RECORDED FOR THIS PLAY".to_owned(),
            Some((0, _)) => "NO PAUSES".to_owned(),
            Some((count, seconds)) => {
                let total = seconds.round() as u64;
                let times = if count == 1 { "TIME" } else { "TIMES" };
                format!("PAUSED {count} {times}  -  {}:{:02} IN TOTAL", total / 60, total % 60)
            }
        };
        ui.rect(926.0, 672.0, 430.0, 42.0, [0.0, 0.0, 0.0, 0.9]);
        let size = fit_text_size(assets, &text, 410.0, 24.0).min(18.0);
        draw_text_centered(&mut ui, assets, &text, 1141.0, 682.0, size, [1.0; 4]);
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

/// The small skin switcher in the top-right corner of the pause menu.
pub fn add_pause_skin(
    frame: &mut UiFrame,
    assets: &UiAssets,
    current: &str,
    width: f32,
    height: f32,
) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (1076.0, 12.0, 278.0, 52.0);
    let label = format!("SKIN: {}  >", clean_text(current, 16));
    draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, &label, false);
    frame.hotspots.push(hotspot(&ui, UiAction::SkinNext, area));
    frame.scene.textured.extend(ui.into_scene().textured);
}

fn draw_label(ui: &mut Ui, assets: &UiAssets, label: &str, row_y: f32) {
    draw_text(ui, assets, label, 120.0, row_y + 16.0, 24.0, assets.active_text);
}

fn draw_stepper(
    ui: &mut Ui,
    assets: &UiAssets,
    row_y: f32,
    value: &str,
    hotspots: &mut Vec<Hotspot>,
    previous: UiAction,
    next: UiAction,
) {
    let left = (560.0, row_y, 52.0, 64.0);
    draw_accent_button(
        ui, assets, left.0, left.1, left.2, left.3, "<", false,
    );
    hotspots.push(hotspot(ui, previous, left));

    let value_rect = (620.0, row_y, 250.0, 64.0);
    ui.rect(value_rect.0, value_rect.1, value_rect.2, value_rect.3, [0.02, 0.04, 0.08, 0.85]);
    let size = fit_text_size(assets, value, value_rect.2 - 24.0, value_rect.3 - 18.0).min(26.0);
    let line_height = assets.font.line_height * size / assets.font.em;
    draw_text_centered(
        ui,
        assets,
        value,
        value_rect.0 + value_rect.2 * 0.5,
        value_rect.1 + (value_rect.3 - line_height) * 0.5,
        size,
        [1.0; 4],
    );

    let right = (880.0, row_y, 52.0, 64.0);
    draw_accent_button(
        ui, assets, right.0, right.1, right.2, right.3, ">", false,
    );
    hotspots.push(hotspot(ui, next, right));
}

/// The simpler supplied blue artwork is for dense secondary/advanced controls.
/// Primary navigation and actions retain the original, more detailed artwork.
fn draw_accent_button(
    ui: &mut Ui, assets: &UiAssets, x: f32, y: f32, width: f32, height: f32,
    label: &str, selected: bool,
) {
    let tint = if selected { [1.0; 4] } else { [0.86, 0.90, 1.0, 1.0] };
    draw_framed(ui, &assets.accent_button, x, y, width, height, tint);
    draw_button_label(ui, assets, x, y, width, height, label);
}

fn draw_menu_button(
    ui: &mut Ui,
    assets: &UiAssets,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    label: &str,
    selected: bool,
) {
    let tint = if selected {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        [0.78, 0.78, 0.82, 1.0]
    };
    if let Some(button) = &assets.menu_button {
        draw_framed(ui, button, x, y, width, height, tint);
    } else {
        ui.rect(x, y, width, height, [0.14, 0.14, 0.18, 0.95]);
    }
    draw_button_label(ui, assets, x, y, width, height, label);
}

fn draw_button_label(ui: &mut Ui, assets: &UiAssets, x: f32, y: f32,
    width: f32, height: f32, label: &str) {
    let size = fit_text_size(assets, label, width - 30.0, height - 20.0).min(34.0);
    let line_height = assets.font.line_height * size / assets.font.em;
    draw_text_centered(
        ui,
        assets,
        label,
        x + width * 0.5,
        y + (height - line_height) * 0.5,
        size,
        [1.0; 4],
    );
}

fn draw_panel_background(
    ui: &mut Ui,
    assets: &UiAssets,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    tint: [f32; 4],
    selected: bool,
) {
    if let Some(button) = &assets.menu_button {
        draw_framed(ui, button, x, y, width, height, tint);
    } else {
        ui.rect(x, y, width, height, [0.12, 0.12, 0.16, 0.9]);
    }
    if selected {
        ui.rect(x, y, width, 2.0, [0.75, 0.92, 1.0, 0.95]);
        ui.rect(x, y + height - 2.0, width, 2.0, [0.75, 0.92, 1.0, 0.95]);
    }
}

fn hotspot(ui: &Ui, action: UiAction, rect: (f32, f32, f32, f32)) -> Hotspot {
    let (x, y, width, height) = ui.window_rect(rect.0, rect.1, rect.2, rect.3);
    Hotspot {
        action,
        x,
        y,
        width,
        height,
    }
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut truncated: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    truncated.push_str("...");
    truncated
}

fn clean_text(text: &str, max_chars: usize) -> String {
    let mut cleaned = String::new();
    for character in text.chars().take(max_chars) {
        cleaned.push(match character {
            '\t' | '\n' | '\r' => ' ',
            other => other,
        });
    }
    cleaned
}

fn supplied_button_image() -> Result<RgbaImage> {
    let source = image::load_from_memory(button_art::PNG)?.to_rgba8();
    // ddd.png is 1000x1000 with the art inside a large transparent canvas.
    // Retain every visible pixel (including antialiased rounded corners), then
    // fit the crop into a reserved atlas slot. Never trim by RGB/black color.
    let (mut left, mut top, mut right, mut bottom) = (source.width(), source.height(), 0, 0);
    for (x, y, pixel) in source.enumerate_pixels() {
        if pixel[3] != 0 {
            left = left.min(x); top = top.min(y);
            right = right.max(x + 1); bottom = bottom.max(y + 1);
        }
    }
    anyhow::ensure!(right > left && bottom > top, "accent button image is empty");
    let crop = image::imageops::crop_imm(&source, left, top, right - left, bottom - top).to_image();
    Ok(fit_ui_box(crop, 320, 126))
}

fn load_image(path: &Path) -> Result<RgbaImage> {
    crate::content_safety::read_image(path)
}

fn load_ui_asset(primary: &Path, fallback: Option<&Path>, names: &[&str]) -> Option<RgbaImage> {
    for folder in std::iter::once(Some(primary))
        .chain(std::iter::once(fallback))
        .flatten()
    {
        for name in names {
            let hd = name.replace(".png", "@2x.png");
            for file in [hd.as_str(), name] {
                if let Ok(image) = load_image(&folder.join(file)) {
                    return Some(image);
                }
            }
        }
    }
    None
}

fn fit_ui_box(image: RgbaImage, max_width: u32, max_height: u32) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width <= max_width && height <= max_height {
        return image;
    }
    let scale = (max_width as f32 / width as f32).min(max_height as f32 / height as f32);
    let new_width = ((width as f32 * scale).round() as u32).max(1);
    let new_height = ((height as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&image, new_width, new_height, FilterType::Triangle)
}

fn fit_background(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width <= BACKGROUND_MAX_WIDTH && height <= BACKGROUND_MAX_HEIGHT {
        return image;
    }
    let scale = (BACKGROUND_MAX_WIDTH as f32 / width as f32)
        .min(BACKGROUND_MAX_HEIGHT as f32 / height as f32);
    let new_width = ((width as f32 * scale).round() as u32).max(1);
    let new_height = ((height as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&image, new_width, new_height, FilterType::Triangle)
}

struct AtlasBuilder {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl AtlasBuilder {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    fn place(&mut self, image: &RgbaImage, x: u32, y: u32) -> Option<TexImage> {
        let (width, height) = image.dimensions();
        if x + width > self.width || y + height > self.height {
            return None;
        }
        let destination_stride = self.width as usize * 4;
        let source = image.as_raw();
        for row in 0..height as usize {
            let source_start = row * width as usize * 4;
            let destination_start =
                (y as usize + row) * destination_stride + x as usize * 4;
            self.pixels[destination_start..destination_start + width as usize * 4]
                .copy_from_slice(&source[source_start..source_start + width as usize * 4]);
        }
        Some(TexImage {
            uv: [
                x as f32 / self.width as f32,
                y as f32 / self.height as f32,
                (x + width) as f32 / self.width as f32,
                (y + height) as f32 / self.height as f32,
            ],
            width: width as f32,
            height: height as f32,
        })
    }
}

fn load_song_select_colours(folder: &Path) -> ([f32; 4], [f32; 4]) {
    let mut active = [1.0, 1.0, 1.0, 1.0];
    let mut inactive = [0.67, 0.67, 0.67, 1.0];
    let Ok(text) = crate::content_safety::read_text(&folder.join("skin.ini")) else {
        return (active, inactive);
    };
    let mut in_colours = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_colours = line[1..line.len() - 1].eq_ignore_ascii_case("Colours");
            continue;
        }
        if !in_colours {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let parsed = parse_colour(value);
            if key.trim().eq_ignore_ascii_case("SongSelectActiveText") {
                if let Some(colour) = parsed {
                    active = colour;
                }
            } else if key.trim().eq_ignore_ascii_case("SongSelectInactiveText") {
                if let Some(colour) = parsed {
                    inactive = colour;
                }
            }
        }
    }
    (active, inactive)
}

fn parse_colour(raw: &str) -> Option<[f32; 4]> {
    let parts: Vec<f32> = raw
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .ok()?;
    if parts.len() < 3 {
        return None;
    }
    let alpha = parts.get(3).copied().unwrap_or(255.0);
    Some([
        parts[0] / 255.0,
        parts[1] / 255.0,
        parts[2] / 255.0,
        alpha / 255.0,
    ])
}
