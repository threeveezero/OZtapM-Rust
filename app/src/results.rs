//! Stable results screen.
//!
//! When the active skin provides the stable results images, the screen is
//! assembled from those real assets (`ranking-panel`, grade, score font,
//! max-combo/accuracy labels and the health graph) at the stable layout
//! positions. A small 5x7 bitmap font is used only for the header metadata and
//! for the rare labels the bundled skin does not provide (for example `MISS`).
//!
//! A coloured-only fallback remains for the case where a skin has no stable
//! results images, so finishing a map is never blocked by a missing asset.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, Context, Result};
use oztapm_engine::hit_result::HitResult;
use oztapm_engine::mania_score::{ManiaScoreState, ScoreRank};

use crate::scene::{Scene, SkinVertex, Vertex};
use crate::skin::SkinAtlas;

pub struct ResultsData {
    pub failed: bool,
    pub score: ManiaScoreState,
    pub health: f64,
    pub rate: f64,
    pub fail_mods: String,
    pub label: String,
    pub creator: String,
    pub auto: bool,
    pub player: String,
    pub assets: Option<ResultsAssets>,
}

#[derive(Clone, Copy, Debug)]
pub struct TexImage {
    pub uv: [f32; 4],
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct ResultsAssets {
    pub white: TexImage,
    pub panel: TexImage,
    pub rank: Option<TexImage>,
    pub max_combo: TexImage,
    pub accuracy: TexImage,
    pub graph: TexImage,
    pub digits: [TexImage; 10],
    pub label_300: TexImage,
    pub label_300g: TexImage,
    pub label_200: TexImage,
    pub label_100: TexImage,
    pub label_50: TexImage,
    pub label_0: TexImage,
}

pub struct LoadedResultsAssets {
    pub atlas: SkinAtlas,
    pub images: ResultsAssets,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum AssetId {
    White,
    Panel,
    Rank,
    MaxCombo,
    Accuracy,
    Graph,
    Digit(u8),
    Label300,
    Label300g,
    Label200,
    Label100,
    Label50,
    Label0,
}

struct RawAsset {
    id: AssetId,
    width: u32,
    height: u32,
    scale: u32,
    pixels: Vec<u8>,
}

const ATLAS_WIDTH: u32 = 4096;
const ATLAS_HEIGHT: u32 = 4096;
const ATLAS_PADDING: u32 = 2;

/// Build the stable-results texture only when the results screen is shown.
/// This keeps the large panel/grade art out of gameplay memory.
pub fn load_results_assets(folder: &Path, rank: Option<ScoreRank>) -> Result<LoadedResultsAssets> {
    let mut raws = Vec::new();

    push_required(&mut raws, AssetId::Panel, folder, "ranking-panel.png")?;
    push_required(&mut raws, AssetId::MaxCombo, folder, "ranking-maxcombo.png")?;
    push_required(&mut raws, AssetId::Accuracy, folder, "ranking-accuracy.png")?;
    push_required(&mut raws, AssetId::Graph, folder, "ranking-graph.png")?;

    for digit in 0..=9 {
        push_required(
            &mut raws,
            AssetId::Digit(digit),
            folder,
            &format!("score-{digit}.png"),
        )?;
    }

    if let Some(rank) = rank {
        let filename = format!("ranking-{}.png", rank_letter(rank));
        push_optional(&mut raws, AssetId::Rank, folder, &filename)?;
    }

    // foxy2920 does not define the mania hit-count labels; the C# result screen
    // falls back to the default stable images. Embed those exact images too so
    // the port matches the C# screen while remaining self-contained.
    push_label(&mut raws, AssetId::Label300, folder, "mania-hit300", include_bytes!("../assets/stable/mania-hit300.png"))?;
    push_label(&mut raws, AssetId::Label300g, folder, "mania-hit300g", include_bytes!("../assets/stable/mania-hit300g.png"))?;
    push_label(&mut raws, AssetId::Label200, folder, "mania-hit200", include_bytes!("../assets/stable/mania-hit200.png"))?;
    push_label(&mut raws, AssetId::Label100, folder, "mania-hit100", include_bytes!("../assets/stable/mania-hit100.png"))?;
    push_label(&mut raws, AssetId::Label50, folder, "mania-hit50", include_bytes!("../assets/stable/mania-hit50.png"))?;
    push_label(&mut raws, AssetId::Label0, folder, "mania-hit0", include_bytes!("../assets/stable/mania-hit0.png"))?;

    // A tiny opaque white swatch lets headers/buttons and bitmap text be drawn
    // in the same textured pass as the skin images, above the results panel.
    raws.push(RawAsset {
        id: AssetId::White,
        scale: 1,
        width: 4,
        height: 4,
        pixels: vec![255; 4 * 4 * 4],
    });

    let (atlas, regions) = pack_assets(raws)?;

    let get = |id: AssetId| -> Result<TexImage> {
        regions
            .get(&id)
            .copied()
            .ok_or_else(|| anyhow!("results asset missing after packing: {id:?}"))
    };

    let mut digits = [TexImage {
        uv: [0.0; 4],
        width: 0.0,
        height: 0.0,
    }; 10];
    for digit in 0..=9 {
        digits[digit as usize] = get(AssetId::Digit(digit))?;
    }

    let images = ResultsAssets {
        white: get(AssetId::White)?,
        panel: get(AssetId::Panel)?,
        rank: regions.get(&AssetId::Rank).copied(),
        max_combo: get(AssetId::MaxCombo)?,
        accuracy: get(AssetId::Accuracy)?,
        graph: get(AssetId::Graph)?,
        digits,
        label_300: get(AssetId::Label300)?,
        label_300g: get(AssetId::Label300g)?,
        label_200: get(AssetId::Label200)?,
        label_100: get(AssetId::Label100)?,
        label_50: get(AssetId::Label50)?,
        label_0: get(AssetId::Label0)?,
    };

    Ok(LoadedResultsAssets { atlas, images })
}

fn push_required(
    raws: &mut Vec<RawAsset>,
    id: AssetId,
    folder: &Path,
    filename: &str,
) -> Result<()> {
    let path = folder.join(filename);
    if !path.is_file() {
        return Err(anyhow!(
            "results screen requires {} (skin folder {})",
            path.display(),
            folder.display()
        ));
    }
    read_asset(raws, id, &path)
}

fn push_optional(
    raws: &mut Vec<RawAsset>,
    id: AssetId,
    folder: &Path,
    filename: &str,
) -> Result<()> {
    let path = folder.join(filename);
    if !path.is_file() {
        return Ok(());
    }
    read_asset(raws, id, &path)
}

fn push_label(
    raws: &mut Vec<RawAsset>,
    id: AssetId,
    folder: &Path,
    name: &str,
    fallback: &[u8],
) -> Result<()> {
    for file in [format!("{name}.png"), format!("{name}-0.png")] {
        let path = folder.join(&file);
        let hd = folder.join(file.replace(".png", "@2x.png"));
        if path.is_file() || hd.is_file() {
            return read_asset(raws, id, &path);
        }
    }
    push_embedded(raws, id, fallback)
}

fn push_embedded(raws: &mut Vec<RawAsset>, id: AssetId, bytes: &[u8]) -> Result<()> {
    let image = image::load_from_memory(bytes)
        .context("decode embedded stable results label")?
        .to_rgba8();
    let (width, height) = image.dimensions();

    // The default stable labels are supplied at @2x. Keep the logical size in
    // the atlas and draw them at the stable LegacyRankingElement scale.

    raws.push(RawAsset {
        id,
        width,
        height,
        scale: 2,
        pixels: image.into_raw(),
    });
    Ok(())
}

fn read_asset(raws: &mut Vec<RawAsset>, id: AssetId, path: &Path) -> Result<()> {
    // Prefer the HD file next to the requested one.
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let hd = path.with_file_name(format!("{stem}@2x.png"));
    let scale = if hd.is_file() || stem.ends_with("@2x") { 2 } else { 1 };
    let path = if hd.is_file() { hd.as_path() } else { path };
    let image = crate::content_safety::read_image(path)?;
    anyhow::ensure!(raws.iter().map(|asset| asset.pixels.len()).sum::<usize>()
        .saturating_add(image.as_raw().len()) <= 128 * 1024 * 1024, "results image memory budget");
    let mut image = image;
    if matches!(id, AssetId::Digit(_)) {
        let inked: Vec<u32> = image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] > 24)
            .map(|(_, y, _)| y)
            .collect();
        if let (Some(&top), Some(&bottom)) = (inked.iter().min(), inked.iter().max()) {
            // Even height so @2x halves cleanly.
            let rows = ((bottom - top + 2) & !1).min(image.height() - top);
            image = image::imageops::crop_imm(&image, 0, top, image.width(), rows).to_image();
        }
    }
    let (width, height) = image.dimensions();
    raws.push(RawAsset {
        id,
        width,
        height,
        scale,
        pixels: image.into_raw(),
    });
    Ok(())
}

fn pack_assets(raws: Vec<RawAsset>) -> Result<(SkinAtlas, HashMap<AssetId, TexImage>)> {
    let width = ATLAS_WIDTH;
    let height = ATLAS_HEIGHT;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let mut regions = HashMap::new();

    let mut raws = raws;
    raws.sort_by(|a, b| b.height.cmp(&a.height).then_with(|| b.width.cmp(&a.width)));

    let mut cursor_x = 0u32;
    let mut cursor_y = 0u32;
    let mut shelf_height = 0u32;

    for raw in raws {
        if cursor_x > 0 && cursor_x + raw.width + ATLAS_PADDING > width {
            cursor_x = 0;
            cursor_y += shelf_height + ATLAS_PADDING;
            shelf_height = 0;
        }

        if cursor_y + raw.height > height {
            return Err(anyhow!(
                "stable results images do not fit in a {width}x{height} atlas"
            ));
        }

        for row in 0..raw.height {
            let source_start = (row * raw.width * 4) as usize;
            let source_end = source_start + (raw.width * 4) as usize;
            let destination_start = (((cursor_y + row) * width + cursor_x) * 4) as usize;
            pixels[destination_start..destination_start + (raw.width * 4) as usize]
                .copy_from_slice(&raw.pixels[source_start..source_end]);
        }

        regions.insert(
            raw.id,
            TexImage {
                uv: [
                    cursor_x as f32 / width as f32,
                    cursor_y as f32 / height as f32,
                    (cursor_x + raw.width) as f32 / width as f32,
                    (cursor_y + raw.height) as f32 / height as f32,
                ],
                width: (raw.width / raw.scale) as f32,
                height: (raw.height / raw.scale) as f32,
            },
        );

        cursor_x += raw.width + ATLAS_PADDING;
        shelf_height = shelf_height.max(raw.height);
    }

    Ok((
        SkinAtlas {
            width,
            height,
            pixels,
        },
        regions,
    ))
}

pub fn build_results_scene(results: &ResultsData, width: f32, height: f32) -> Scene {
    match &results.assets {
        Some(assets) => build_skin_results_scene(results, assets, width, height),
        None => build_fallback_results_scene(results, width, height),
    }
}

fn build_skin_results_scene(
    results: &ResultsData,
    assets: &ResultsAssets,
    width: f32,
    height: f32,
) -> Scene {
    let mut ui = Ui::new(width, height, 1366.0, 768.0, Some(assets.white.uv));
    let white = [0.96, 0.97, 1.0, 1.0];
    let grey = [0.66, 0.70, 0.78, 1.0];
    let accent = if results.failed {
        [1.0, 0.28, 0.30, 1.0]
    } else {
        [1.0, 0.82, 0.30, 1.0]
    };

    // Stable background and artwork.
    // Keep the selected beatmap background visible behind the skin panel.
    ui.fill([0.0, 0.0, 0.0, 0.30]);
    ui.image(&assets.panel, 0.0, 102.4, 1.0, [1.0, 1.0, 1.0, 1.0]);

    // Health graph background and a simple final-health trace.
    ui.image(&assets.graph, 256.0, 608.0, 1.0, [1.0, 1.0, 1.0, 1.0]);
    let health = results.health.clamp(0.0, 1.0) as f32;
    let graph_y = 618.0 + (1.0 - health) * 130.0;
    ui.rect(266.0, graph_y, 290.0, 2.0, [0.52, 0.84, 0.28, 1.0]);

    // Stable grade art, anchored to the top-right.
    if let Some(rank) = &assets.rank {
        ui.image_centered(rank, 1174.0, 320.0, 1.0, [1.0, 1.0, 1.0, 1.0]);
    } else if results.failed {
        ui.text_centered("FAILED", 1174.0, 290.0, 5.0, accent);
    }

    // Header strip and metadata.
    ui.rect(0.0, 0.0, 1366.0, 96.0, [0.0, 0.0, 0.0, 0.82]);
    let title = sanitize_label(&results.label, 74);
    ui.text(&title, 4.0, 2.0, 3.0, white);
    let creator = sanitize_label(&results.creator, 48);
    ui.text(&format!("BEATMAP BY {creator}"), 4.0, 28.0, 2.0, grey);
    let player = sanitize_label(&results.player, 24);
    let played_by = if results.auto { "OSU!TOPUS" } else { &player };
    ui.text(&format!("PLAYED BY {played_by}"), 4.0, 44.0, 2.0, grey);

    // Main score, zero-padded to seven digits like stable's standardised mode.
    let score_text = format!("{:07}", results.score.total_score);
    draw_digits_centered(
        &mut ui,
        assets,
        &score_text,
        350.0,
        200.0,
        1.3,
        0.0,
        2.0,
        white,
    );

    // Stable max-combo / accuracy labels and values.
    ui.image(&assets.max_combo, 8.0, 480.0, 1.0, [1.0, 1.0, 1.0, 1.0]);
    ui.image(&assets.accuracy, 291.2, 480.0, 1.0, [1.0, 1.0, 1.0, 1.0]);
    draw_value(
        &mut ui,
        assets,
        &format!("{}X", results.score.highest_combo),
        46.0,
        634.0,
        1.05,
        white,
    );
    draw_value(
        &mut ui,
        assets,
        &format!("{:.2}%", results.score.accuracy * 100.0),
        316.0,
        634.0,
        1.05,
        white,
    );

    // Mania stable hit counts. Perfect is the 300g/300g column, Great is the
    // 300 column, Good is 200, Ok is 100, Meh is 50.
    let count = |result: HitResult| {
        results
            .score
            .score_result_counts
            .get(&result)
            .copied()
            .unwrap_or(0)
    };

    let count_labels = [
        (&assets.label_300, 64.0, 256.0, count(HitResult::Great)),
        (&assets.label_300g, 384.0, 256.0, count(HitResult::Perfect)),
        (&assets.label_200, 64.0, 352.0, count(HitResult::Good)),
        (&assets.label_100, 384.0, 352.0, count(HitResult::Ok)),
        (&assets.label_50, 64.0, 448.0, count(HitResult::Meh)),
    ];

    for (label, x, y, value) in count_labels {
        ui.image_centered(label, x, y, 0.5, [1.0, 1.0, 1.0, 1.0]);
        let value_x = if x < 200.0 { 134.0 } else { 458.0 };
        draw_value(
            &mut ui,
            assets,
            &format!("{value}X"),
            value_x,
            y - 14.0,
            1.05,
            white,
        );
    }

    ui.image_centered(&assets.label_0, 384.0, 448.0, 0.5, [1.0, 1.0, 1.0, 1.0]);
    draw_value(
        &mut ui,
        assets,
        &format!("{}X", count(HitResult::Miss)),
        458.0,
        448.0 - 14.0,
        1.05,
        white,
    );

    // Stable retry button and OZtapM's small back button, both decorative in
    // the sense that the keyboard remains the primary control (Tab / Esc).
    ui.rect(1158.0, 488.0, 102.0, 26.0, [0.94, 0.95, 0.97, 1.0]);
    ui.text_centered("RETRY", 1209.0, 495.0, 1.8, [0.07, 0.08, 0.10, 1.0]);
    ui.rect(16.0, 704.0, 160.0, 42.0, [0.10, 0.11, 0.14, 0.92]);
    ui.text_centered("BACK", 96.0, 716.0, 2.0, white);

    Scene {
        colored: ui.colored,
        textured: ui.textured,
    }
}

fn build_fallback_results_scene(results: &ResultsData, width: f32, height: f32) -> Scene {
    let mut ui = Ui::new(width, height, 1280.0, 720.0, None);
    let accent = if results.failed {
        [1.0, 0.28, 0.30, 1.0]
    } else {
        [1.0, 0.74, 0.28, 1.0]
    };
    let text = [0.93, 0.95, 1.0, 1.0];
    let label = [0.55, 0.62, 0.74, 1.0];

    // Fallback results are drawn over the map background.
    ui.fill([0.008, 0.012, 0.020, 0.72]);
    ui.rect(88.0, 28.0, 1104.0, 664.0, [0.12, 0.16, 0.22, 1.0]);
    ui.rect(92.0, 32.0, 1096.0, 656.0, [0.030, 0.045, 0.070, 1.0]);
    ui.rect(92.0, 32.0, 1096.0, 6.0, accent);

    let title = if results.failed { "FAILED" } else { "RESULTS" };
    ui.text_centered(title, 640.0, 55.0, 5.0, accent);

    let map_label = sanitize_label(&results.label, 58);
    if !map_label.is_empty() {
        ui.text_centered(&map_label, 640.0, 106.0, 2.0, label);
    }

    let rank = if results.failed {
        "F"
    } else {
        rank_letter(results.score.rank)
    };
    let rank_color = if results.failed {
        accent
    } else {
        rank_rank_color(results.score.rank)
    };
    ui.text_centered(rank, 252.0, 182.0, 18.0, rank_color);
    ui.text_centered("RANK", 252.0, 340.0, 2.0, label);

    ui.text("SCORE", 430.0, 150.0, 2.0, label);
    ui.text(
        &format_int_with_commas(results.score.total_score),
        430.0,
        172.0,
        7.0,
        text,
    );

    ui.text("ACCURACY", 430.0, 270.0, 2.0, label);
    ui.text(
        &format!("{:.2}%", results.score.accuracy * 100.0),
        430.0,
        292.0,
        4.0,
        text,
    );
    ui.text("MAX COMBO", 760.0, 270.0, 2.0, label);
    ui.text(
        &format!("{}X", results.score.highest_combo),
        760.0,
        292.0,
        4.0,
        text,
    );

    ui.text("HP", 430.0, 380.0, 2.0, label);
    ui.text(
        &format!("{:.1}%", results.health * 100.0),
        430.0,
        400.0,
        3.0,
        text,
    );
    ui.text("RATE", 640.0, 380.0, 2.0, label);
    ui.text(&format!("{:.2}X", results.rate), 640.0, 400.0, 3.0, text);
    ui.text("MODS", 850.0, 380.0, 2.0, label);
    let mods = if results.fail_mods.is_empty() {
        "NONE".to_owned()
    } else {
        results.fail_mods.clone()
    };
    ui.text(&mods, 850.0, 400.0, 3.0, text);

    let counts = &results.score.score_result_counts;
    let count = |result: HitResult| counts.get(&result).copied().unwrap_or(0);
    draw_fallback_count(
        &mut ui,
        "PERFECT",
        count(HitResult::Perfect),
        430.0,
        500.0,
        [1.0, 0.82, 0.30, 1.0],
    );
    draw_fallback_count(
        &mut ui,
        "GREAT",
        count(HitResult::Great),
        650.0,
        500.0,
        [0.45, 0.95, 0.50, 1.0],
    );
    draw_fallback_count(
        &mut ui,
        "GOOD",
        count(HitResult::Good),
        870.0,
        500.0,
        [0.42, 0.72, 1.0, 1.0],
    );
    draw_fallback_count(
        &mut ui,
        "OK",
        count(HitResult::Ok),
        430.0,
        545.0,
        [0.92, 0.74, 0.42, 1.0],
    );
    draw_fallback_count(
        &mut ui,
        "MEH",
        count(HitResult::Meh),
        650.0,
        545.0,
        [0.80, 0.52, 0.92, 1.0],
    );
    let misses = count(HitResult::Miss);
    draw_fallback_count(
        &mut ui,
        "MISS",
        misses,
        870.0,
        545.0,
        if misses > 0 {
            [1.0, 0.35, 0.38, 1.0]
        } else {
            [0.55, 0.45, 0.48, 1.0]
        },
    );
    ui.text_centered(
        "TAB RETRY   ESC QUIT",
        640.0,
        630.0,
        2.0,
        [0.60, 0.66, 0.78, 1.0],
    );

    Scene {
        colored: ui.colored,
        textured: Vec::new(),
    }
}

fn draw_fallback_count(ui: &mut Ui, name: &str, count: i32, x: f32, y: f32, color: [f32; 4]) {
    ui.text(name, x, y, 2.0, color);
    let width = ui.text_width(name, 2.0);
    ui.text(&count.to_string(), x + width + 8.0, y - 5.0, 3.0, color);
}

fn draw_digits_centered(
    ui: &mut Ui,
    assets: &ResultsAssets,
    text: &str,
    center_x: f32,
    center_y: f32,
    scale: f32,
    overlap: f32,
    spacing: f32,
    color: [f32; 4],
) {
    let width: f32 = text
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(|d| (assets.digits[d as usize].width + spacing - overlap) * scale)
        .sum();
    let mut cursor = center_x - width * 0.5;
    for digit in text.chars().filter_map(|c| c.to_digit(10)) {
        let image = &assets.digits[digit as usize];
        ui.image(image, cursor, center_y - image.height * scale * 0.5, scale, color);
        cursor += (image.width + spacing - overlap) * scale;
    }
}

fn draw_value(
    ui: &mut Ui,
    assets: &ResultsAssets,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    color: [f32; 4],
) {
    let mut cursor = x;

    for character in text.chars() {
        match character {
            '0'..='9' => {
                let digit = character.to_digit(10).unwrap() as usize;
                // `y` is the vertical centre of the value.
                let image = &assets.digits[digit];
                ui.image(image, cursor, y - image.height * scale * 0.5, scale, color);
                cursor += image.width * scale;
            }
            '.' => {
                let bitmap_scale = 1.6 * scale;
                let padding = 4.0 * scale;
                let top = y + assets.digits[0].height * scale * 0.5 - 7.0 * bitmap_scale;
                ui.text(".", cursor + padding, top, bitmap_scale, color);
                cursor += padding + 4.0 * bitmap_scale;
            }
            '%' => {
                let bitmap_scale = 1.5 * scale;
                let padding = 5.0 * scale;
                let top = y - assets.digits[0].height * scale * 0.5;
                ui.text("%", cursor + padding, top, bitmap_scale, color);
                cursor += padding + 5.0 * bitmap_scale;
            }
            _ => {}
        }
    }
}

fn rank_letter(rank: ScoreRank) -> &'static str {
    match rank {
        ScoreRank::X => "X",
        ScoreRank::S => "S",
        ScoreRank::A => "A",
        ScoreRank::B => "B",
        ScoreRank::C => "C",
        ScoreRank::D => "D",
        ScoreRank::F => "F",
    }
}

fn rank_rank_color(rank: ScoreRank) -> [f32; 4] {
    match rank {
        ScoreRank::X | ScoreRank::S => [1.0, 0.82, 0.30, 1.0],
        ScoreRank::A | ScoreRank::B => [0.82, 0.92, 1.0, 1.0],
        ScoreRank::C | ScoreRank::D => [0.72, 0.78, 0.88, 1.0],
        ScoreRank::F => [1.0, 0.35, 0.38, 1.0],
    }
}

fn format_int_with_commas(value: i64) -> String {
    let raw = value.to_string();
    let mut output = String::with_capacity(raw.len() + raw.len() / 3);

    for (index, character) in raw.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            output.push(',');
        }
        output.push(character);
    }

    output.chars().rev().collect()
}

fn sanitize_label(label: &str, limit: usize) -> String {
    let mut output = String::new();

    for character in label.chars() {
        let upper = character.to_ascii_uppercase();
        if upper.is_ascii_alphanumeric() || " .-:/+%()#!_[]".contains(upper) {
            output.push(upper);
        } else {
            output.push(' ');
        }
    }

    let mut collapsed = String::new();
    for part in output.split_whitespace() {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(part);
    }

    if collapsed.chars().count() > limit {
        collapsed = collapsed.chars().take(limit).collect();
    }

    collapsed
}

pub(crate) struct Ui {
    width: f32,
    height: f32,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
    white_uv: Option<[f32; 4]>,
    colored: Vec<Vertex>,
    textured: Vec<SkinVertex>,
}

impl Ui {
    pub(crate) fn new(
        width: f32,
        height: f32,
        base_width: f32,
        base_height: f32,
        white_uv: Option<[f32; 4]>,
    ) -> Self {
        let scale = (width / base_width).min(height / base_height).max(0.0001);
        let offset_x = (width - base_width * scale) * 0.5;
        let offset_y = (height - base_height * scale) * 0.5;

        Self {
            width,
            height,
            scale,
            offset_x,
            offset_y,
            white_uv,
            colored: Vec::with_capacity(4096),
            textured: Vec::with_capacity(4096),
        }
    }

    pub(crate) fn fill(&mut self, color: [f32; 4]) {
        if let Some(white) = self.white_uv {
            self.textured_uv(-1.0, -1.0, 1.0, 1.0, white, color);
        } else {
            let vertices = [
                Vertex {
                    position: [-1.0, 1.0],
                    color,
                },
                Vertex {
                    position: [-1.0, -1.0],
                    color,
                },
                Vertex {
                    position: [1.0, -1.0],
                    color,
                },
                Vertex {
                    position: [-1.0, 1.0],
                    color,
                },
                Vertex {
                    position: [1.0, -1.0],
                    color,
                },
                Vertex {
                    position: [1.0, 1.0],
                    color,
                },
            ];
            self.colored.extend_from_slice(&vertices);
        }
    }

    pub(crate) fn rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: [f32; 4]) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }

        if let Some(white) = self.white_uv {
            let (nx0, ny0, nx1, ny1) = self.ndc(x, y, x + width, y + height);
            self.textured_uv(nx0, ny0, nx1, ny1, white, color);
        } else {
            let (nx0, ny0, nx1, ny1) = self.ndc(x, y, x + width, y + height);
            let top_left = Vertex {
                position: [nx0, ny0],
                color,
            };
            let bottom_left = Vertex {
                position: [nx0, ny1],
                color,
            };
            let bottom_right = Vertex {
                position: [nx1, ny1],
                color,
            };
            let top_right = Vertex {
                position: [nx1, ny0],
                color,
            };
            self.colored.extend_from_slice(&[
                top_left,
                bottom_left,
                bottom_right,
                top_left,
                bottom_right,
                top_right,
            ]);
        }
    }

    pub(crate) fn image(&mut self, image: &TexImage, x: f32, y: f32, scale: f32, color: [f32; 4]) {
        self.image_rect(
            image,
            x,
            y,
            image.width * scale,
            image.height * scale,
            color,
        );
    }

    pub(crate) fn image_centered(
        &mut self,
        image: &TexImage,
        center_x: f32,
        center_y: f32,
        scale: f32,
        color: [f32; 4],
    ) {
        self.image(
            image,
            center_x - image.width * scale * 0.5,
            center_y - image.height * scale * 0.5,
            scale,
            color,
        );
    }

    pub(crate) fn image_rect(
        &mut self,
        image: &TexImage,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [f32; 4],
    ) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let (nx0, ny0, nx1, ny1) = self.ndc(x, y, x + width, y + height);
        self.textured_uv(nx0, ny0, nx1, ny1, image.uv, color);
    }

    fn ndc(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (f32, f32, f32, f32) {
        let x0 = self.offset_x + x0 * self.scale;
        let y0 = self.offset_y + y0 * self.scale;
        let x1 = self.offset_x + x1 * self.scale;
        let y1 = self.offset_y + y1 * self.scale;

        (
            x0 / self.width * 2.0 - 1.0,
            1.0 - y0 / self.height * 2.0,
            x1 / self.width * 2.0 - 1.0,
            1.0 - y1 / self.height * 2.0,
        )
    }

    fn textured_uv(
        &mut self,
        nx0: f32,
        ny0: f32,
        nx1: f32,
        ny1: f32,
        uv: [f32; 4],
        color: [f32; 4],
    ) {
        let [u0, v0, u1, v1] = uv;
        let top_left = SkinVertex {
            position: [nx0, ny0],
            uv: [u0, v0],
            color,
        };
        let bottom_left = SkinVertex {
            position: [nx0, ny1],
            uv: [u0, v1],
            color,
        };
        let bottom_right = SkinVertex {
            position: [nx1, ny1],
            uv: [u1, v1],
            color,
        };
        let top_right = SkinVertex {
            position: [nx1, ny0],
            uv: [u1, v0],
            color,
        };

        self.textured.extend_from_slice(&[
            top_left,
            bottom_left,
            bottom_right,
            top_left,
            bottom_right,
            top_right,
        ]);
    }

    pub(crate) fn text_width(&self, text: &str, scale: f32) -> f32 {
        let count = text.chars().count();
        if count == 0 {
            0.0
        } else {
            (count as f32 * 6.0 - 1.0) * scale
        }
    }

    pub(crate) fn text(&mut self, text: &str, x: f32, y: f32, scale: f32, color: [f32; 4]) {
        let mut cursor = x;

        for character in text.chars() {
            let glyph = glyph(character.to_ascii_uppercase());

            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..5 {
                    if bits & (1 << (4 - column)) != 0 {
                        self.rect(
                            cursor + column as f32 * scale,
                            y + row as f32 * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }

            cursor += 6.0 * scale;
        }
    }

    pub(crate) fn text_centered(&mut self, text: &str, center_x: f32, y: f32, scale: f32, color: [f32; 4]) {
        let width = self.text_width(text, scale);
        self.text(text, center_x - width * 0.5, y, scale, color);
    }

    pub(crate) fn into_scene(self) -> Scene {
        Scene {
            colored: self.colored,
            textured: self.textured,
        }
    }

    /// Convert a rectangle in the UI's base coordinate space into window
    /// pixels for mouse hit-testing.
    pub(crate) fn window_rect(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32, f32, f32) {
        (
            self.offset_x + x * self.scale,
            self.offset_y + y * self.scale,
            width * self.scale,
            height * self.scale,
        )
    }
}

fn glyph(character: char) -> [u8; 7] {
    match character {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110,
        ],
        ',' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110, 0b01100,
        ],
        '%' => [
            0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '=' => [
            0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        '<' => [
            0b00001, 0b00010, 0b00100, 0b01000, 0b00100, 0b00010, 0b00001,
        ],
        '>' => [
            0b10000, 0b01000, 0b00100, 0b00010, 0b00100, 0b01000, 0b10000,
        ],
        '?' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
        '[' => [
            0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
        ],
        ']' => [
            0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
        ],
        '\'' => [
            0b00100, 0b00100, 0b01000, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        '\u{20}' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        _ => [0b00000; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_foxy_stable_results_assets() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("skins")
            .join("foxy2920");
        let loaded = load_results_assets(&folder, Some(ScoreRank::S))
            .expect("load foxy2920 stable results assets");

        assert_eq!(loaded.atlas.width, 4096);
        assert_eq!(loaded.atlas.height, 4096);
        assert!(loaded.images.panel.width > 1000.0);
        assert!(loaded.images.rank.is_some());
        assert!(loaded.images.label_300.width > 0.0);
        assert!(loaded.images.label_300g.width > 0.0);
        assert!(loaded.images.label_0.width > 0.0);
        assert!(loaded.images.digits[0].width > 0.0);
    }
}
