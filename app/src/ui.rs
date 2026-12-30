//! Native menu, song-select, background, and pause-screen composition.
//!
//! Uses the skin's menu/pause art (`menu-background`, `menu-button-background`,
//! `pause-overlay`, `pause-continue/retry/back`) and the selected beatmap
//! background. Text is the small bitmap font already used by the results
//! screen, so no font dependency or text renderer is introduced.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use fontdue::{Font, FontSettings};
use image::{imageops::FilterType, RgbaImage};

use crate::library::Library;
use crate::results::{TexImage, Ui};
use crate::scene::Scene;
use crate::skin::SkinAtlas;
use crate::{key_code_label, Settings};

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
    PlayGame,
    OpenSettings,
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
    RateStepDown,
    RateStepUp,
    RateFineDown,
    BrightnessSet(u8),
    RateFineUp,
    ModeSelectBack,
    BrightnessDown,
    BrightnessUp,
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
    pub menu_button: Option<TexImage>,
    pub pause_overlay: Option<TexImage>,
    pub pause_continue: Option<TexImage>,
    pub pause_retry: Option<TexImage>,
    pub pause_back: Option<TexImage>,
    pub fail_background: Option<TexImage>,
    pub song_preview_image: Option<TexImage>,
    pub active_text: [f32; 4],
    pub inactive_text: [f32; 4],
    font: FontAtlas,
}

impl UiAssets {
    /// Take the packed atlas for upload while keeping the UV regions for scene
    /// construction. The replacement placeholder is never used for rendering.
    pub fn take_atlas(&mut self) -> SkinAtlas {
        std::mem::replace(
            &mut self.atlas,
            SkinAtlas {
                width: 1,
                height: 1,
                pixels: vec![0; 4],
            },
        )
    }

    /// Build one UI atlas. `background` is the selected beatmap background;
    /// when `None`, the skin's `menu-background` is used for the main menu.
    pub fn build(skin_folder: &Path, background: Option<&Path>) -> Result<Self> {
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

        let menu_button = load_ui_asset(
            skin_folder,
            bundled.as_deref(),
            &["menu-button-background.png"],
        )
        .map(|image| fit_ui_box(image, 960, 128)); // the font starts just below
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
        let font = build_font_atlas(&mut atlas)?;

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
            menu_button: menu_button_region,
            pause_overlay: pause_overlay_region,
            pause_continue: pause_continue_region,
            pause_retry: pause_retry_region,
            pause_back: pause_back_region,
            fail_background: fail_background_region,
            song_preview_image: song_preview_image_region,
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
    ui.rect(0.0, 0.0, BASE_WIDTH, BASE_HEIGHT, [0.0, 0.0, 0.0, 0.55]);

    let logo_height = 140.0;
    let logo_width = logo_height * assets.logo.width / assets.logo.height;
    let logo_y = (202.0 - logo_height) * 0.5;
    ui.image_rect(
        &assets.logo,
        683.0 - logo_width * 0.5,
        logo_y,
        logo_width,
        logo_height,
        [1.0; 4],
    );
    draw_text_centered(
        &mut ui,
        assets,
        &format!(
            "MODE: {}   SPEED: {:.2}X",
            if auto_play { "AUTO" } else { "MANUAL" },
            rate
        ),
        683.0,
        202.0,
        22.0,
        assets.active_text,
    );

    let mut hotspots = Vec::new();
    let play = (483.0, 238.0, 400.0, 76.0);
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

    let mode = (483.0, 328.0, 400.0, 76.0);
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

    let settings = (483.0, 418.0, 400.0, 76.0);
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

    let quit = (483.0, 508.0, 400.0, 76.0);
    draw_menu_button(
        &mut ui,
        assets,
        quit.0,
        quit.1,
        quit.2,
        quit.3,
        "QUIT",
        false,
    );
    hotspots.push(hotspot(&ui, UiAction::Quit, quit));

    draw_text_centered(
        &mut ui,
        assets,
        &format!(
            "{} SONGS LOADED   -   DROP .OSZ / .OSK TO ADD   -   S SETTINGS   -   M MODE",
            library.packs.len()
        ),
        683.0,
        660.0,
        16.0,
        [0.75, 0.78, 0.84, 1.0],
    );
    UiFrame {
        scene: ui.into_scene(),
        hotspots,
    }
}

pub fn build_song_select(
    assets: &UiAssets,
    library: &Library,
    selected_pack: usize,
    selected_difficulty: usize,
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
    let visible_packs = 5usize;
    let first_pack = selected_pack
        .saturating_sub(2)
        .min(library.packs.len().saturating_sub(visible_packs));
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

        let visible_difficulties = 5usize;
        let first_difficulty = selected_difficulty
            .saturating_sub(2)
            .min(pack.difficulties.len().saturating_sub(visible_difficulties));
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
            let version = truncate_text(&difficulty.version, 30);
            draw_text(
                &mut ui,
                assets,
                &version,
                988.0,
                y + 5.0,
                fit_text_size(assets, &version, 232.0, 20.0).min(16.0),
                if selected {
                    assets.active_text
                } else {
                    assets.inactive_text
                },
            );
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
    draw_menu_button(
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
    draw_menu_button(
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

    let back = (483.0, 592.0, 400.0, 68.0);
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
        draw_menu_button(&mut ui, assets, rect.0, rect.1, rect.2, rect.3, label, false);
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
        draw_menu_button(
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
        draw_menu_button(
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
    draw_menu_button(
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

    // Background brightness lives in the bottom-right corner so it is
    // available without turning the pause menu into another full-size page.
    ui.rect(1030.0, 680.0, 310.0, 70.0, [0.0, 0.0, 0.0, 0.72]);
    draw_text(
        &mut ui,
        assets,
        "BRIGHTNESS",
        1042.0,
        686.0,
        15.0,
        [0.82, 0.86, 0.94, 1.0],
    );
    draw_text_centered(
        &mut ui,
        assets,
        &format!("{:.0}%", brightness * 100.0),
        1247.0,
        686.0,
        18.0,
        [1.0; 4],
    );
    // Click or drag along the track.
    let filled = 260.0 * brightness.clamp(0.0, 1.0) as f32;
    ui.rect(1050.0, 726.0, 260.0, 6.0, [1.0, 1.0, 1.0, 0.25]);
    ui.rect(1050.0, 726.0, filled, 6.0, [1.0, 0.4, 0.65, 1.0]);
    ui.rect(1044.0 + filled, 716.0, 12.0, 26.0, [1.0; 4]);
    for step in 0..=20u8 {
        let area = (1050.0 + 13.0 * f32::from(step) - 6.5, 712.0, 13.0, 36.0);
        hotspots.push(hotspot(&ui, UiAction::BrightnessSet(step), area));
    }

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
    draw_menu_button(
        ui, assets, left.0, left.1, left.2, left.3, "<", false,
    );
    hotspots.push(hotspot(ui, previous, left));

    let value_rect = (620.0, row_y, 250.0, 64.0);
    draw_panel_background(ui, assets, value_rect.0, value_rect.1, value_rect.2, value_rect.3, [0.7, 0.7, 0.74, 0.85], false);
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
    draw_menu_button(
        ui, assets, right.0, right.1, right.2, right.3, ">", false,
    );
    hotspots.push(hotspot(ui, next, right));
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
        [0.68, 0.86, 1.0, 1.0]
    } else {
        [0.85, 0.85, 0.88, 1.0]
    };
    if let Some(button) = &assets.menu_button {
        ui.image_rect(button, x, y, width, height, tint);
    } else {
        ui.rect(x, y, width, height, [0.14, 0.14, 0.18, 0.95]);
    }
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
        ui.image_rect(button, x, y, width, height, tint);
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

fn load_image(path: &Path) -> Result<RgbaImage> {
    Ok(image::open(path)
        .with_context(|| format!("open UI image {}", path.display()))?
        .to_rgba8())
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
    let Ok(text) = fs::read_to_string(folder.join("skin.ini")) else {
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
