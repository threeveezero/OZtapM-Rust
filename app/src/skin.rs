//! Minimal legacy mania skin loader for the native client.
//!
//! The current OZtapM skin (foxy2920) is a stable-style skin with a 4K mania
//! section. This module reads that section, resolves its 4K note/head/tail/key
//! images, packs the used images into one atlas, and preserves the layout
//! values that affect the playfield (column widths/spacing and hit position).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

const DEFAULT_COLUMN_SIZE: f32 = 30.0 * 1.6;
pub const DEFAULT_HIT_POSITION: f32 = (480.0 - 402.0) * 1.6;
const STABLE_MAGIC_SCALE: f32 = 1.6;
const DEFAULT_COMBO_POSITION: f32 = 111.0 * STABLE_MAGIC_SCALE;
const DEFAULT_SCORE_POSITION: f32 = 300.0 * STABLE_MAGIC_SCALE;

#[derive(Clone, Copy, Debug)]
pub struct SkinRegion {
    pub uv: [f32; 4],
    /// Logical (`@2x`-aware) pixel size. HUD images (combo glyphs and hit
    /// judgements) are drawn at these dimensions; mania notes use the column
    /// width and the aspect ratio instead.
    pub logical_width: f32,
    pub logical_height: f32,
    /// Original height / width ratio. Very thin sprites (foxy2920's 128x1 hold
    /// tail) are expanded to a few repeated rows in the atlas for stable
    /// sampling, while this ratio keeps their on-screen height correct.
    pub aspect: f32,
    /// Normalised position where a hold-body PNG's top alpha fade becomes
    /// opaque. Used to reproduce the faded tail from the skin's LNB image.
    pub body_fade_end_v: f32,
}

#[derive(Clone, Debug)]
pub struct SkinColumn {
    pub note: Option<SkinRegion>,
    pub head: Option<SkinRegion>,
    pub body: Option<SkinRegion>,
    pub tail: Option<SkinRegion>,
    pub key: Option<SkinRegion>,
    pub key_down: Option<SkinRegion>,
}

#[derive(Clone, Copy, Debug)]
pub struct HudComponentLayout {
    pub scale: [f32; 2],
    pub accuracy_display: u32,
}

impl Default for HudComponentLayout {
    fn default() -> Self {
        Self {
            scale: [0.96, 0.96],
            accuracy_display: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HudLayout {
    pub score: HudComponentLayout,
    pub accuracy: HudComponentLayout,
}

impl Default for HudLayout {
    fn default() -> Self {
        Self {
            score: HudComponentLayout::default(),
            accuracy: HudComponentLayout {
                scale: [0.576, 0.576],
                accuracy_display: 0,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Skin {
    pub columns: Vec<SkinColumn>,
    pub hit_position: f32,
    pub column_widths: Vec<f32>,
    pub column_spacings: Vec<f32>,
    pub colours: Vec<[f32; 4]>,
    pub show_judgement_line: bool,
    pub keys_under_notes: bool,
    /// 768-unit (lazer/stable) center Y of the gameplay combo counter.
    pub combo_position: f32,
    /// 768-unit center Y of the gameplay hit judgement popup.
    pub score_position: f32,
    pub combo_overlap: f32,
    pub combo_hold_colour: [f32; 4],
    /// `combo-0` .. `combo-9`, loaded from the `[Fonts]` `ComboPrefix`.
    pub combo_digits: Option<[SkinRegion; 10]>,
    /// Hit300g, Hit300, Hit200, Hit100, Hit50, Hit0 in that order.
    pub judgement_images: [Option<SkinRegion>; 6],
    pub stage_hint: Option<SkinRegion>,
    /// Score/accuracy HUD placement from the skin's lazer HUD layout JSON.
    pub hud_layout: HudLayout,
    pub score_overlap: f32,
    pub score_digits: Option<[SkinRegion; 10]>,
    pub score_comma: Option<SkinRegion>,
    pub score_dot: Option<SkinRegion>,
    pub score_percent: Option<SkinRegion>,
    pub score_x: Option<SkinRegion>,
    pub atlas_width: u32,
    pub atlas_height: u32,
}

pub struct SkinAtlas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct LoadedSkin {
    pub skin: Skin,
    pub atlas: SkinAtlas,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum ImageKind {
    Full,
    BodyTexture,
    /// HUD images: @2x textures are downscaled to their logical size so the
    /// gameplay atlas does not carry two copies of the same artwork.
    Hud,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Slot {
    Note,
    Head,
    Body,
    Tail,
    Key,
    KeyDown,
}

impl Slot {
    fn all() -> [Self; 6] {
        [
            Self::Note,
            Self::Head,
            Self::Body,
            Self::Tail,
            Self::Key,
            Self::KeyDown,
        ]
    }

    fn config_key(self, column: usize) -> String {
        match self {
            Self::Note => format!("noteimage{column}"),
            Self::Head => format!("noteimage{column}h"),
            Self::Body => format!("noteimage{column}l"),
            Self::Tail => format!("noteimage{column}t"),
            Self::Key => format!("keyimage{column}"),
            Self::KeyDown => format!("keyimage{column}d"),
        }
    }

    fn default_name(self, column: usize, key_count: usize) -> String {
        let kind = if key_count % 2 == 1 && column == key_count / 2 {
            "S"
        } else if column.min(key_count - 1 - column) % 2 == 0 {
            "1"
        } else {
            "2"
        };
        match self {
            Self::Note => format!("mania-note{kind}"),
            Self::Head => format!("mania-note{kind}H"),
            Self::Body => format!("mania-note{kind}L"),
            Self::Tail => format!("mania-note{kind}T"),
            Self::Key => format!("mania-key{kind}"),
            Self::KeyDown => format!("mania-key{kind}D"),
        }
    }

    fn is_body(self) -> bool {
        self == Self::Body
    }
}

struct AtlasImage {
    width: u32,
    height: u32,
    logical_width: f32,
    logical_height: f32,
    aspect: f32,
    body_fade_end_v: f32,
    rgba: Vec<u8>,
}

impl Skin {
    pub fn load(folder: &Path, key_count: usize) -> Result<LoadedSkin> {
        anyhow::ensure!((1..=18).contains(&key_count), "unsupported key count");
        let ini_path = folder.join("skin.ini");
        let ini = crate::content_safety::read_text(&ini_path)
            .with_context(|| format!("read skin configuration {}", ini_path.display()))?;
        let section = find_mania_section(&ini, key_count).ok_or_else(|| {
            anyhow!("skin has no [Mania] section with Keys: {key_count}")
        })?;
        let fonts = find_named_section(&ini, "Fonts").unwrap_or_default();
        let combo_prefix = fonts
            .get("comboprefix")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .unwrap_or("score")
            .to_owned();
        let combo_overlap = fonts
            .get("combooverlap")
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(0.0);
        let score_prefix = fonts
            .get("scoreprefix")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .unwrap_or("score")
            .to_owned();
        let score_overlap = fonts
            .get("scoreoverlap")
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(0.0);
        let hud_layout = load_hud_layout(folder).unwrap_or_default();
        let combo_position = section
            .get("comboposition")
            .and_then(|value| value.parse::<f32>().ok())
            .map(|value| value * STABLE_MAGIC_SCALE)
            .unwrap_or(DEFAULT_COMBO_POSITION);
        let score_position = section
            .get("scoreposition")
            .and_then(|value| value.parse::<f32>().ok())
            .map(|value| value * STABLE_MAGIC_SCALE)
            .unwrap_or(DEFAULT_SCORE_POSITION);
        let combo_hold_colour = section
            .get("colourhold")
            .and_then(|value| parse_colour(value))
            .unwrap_or([1.0, 191.0 / 255.0, 51.0 / 255.0, 1.0]);

        let column_widths = parse_array(&section, "columnwidth", key_count, DEFAULT_COLUMN_SIZE, true);
        let column_spacings = parse_array(
            &section,
            "columnspacing",
            key_count.saturating_sub(1),
            0.0,
            true,
        );
        let hit_position = section
            .get("hitposition")
            .and_then(|value| value.parse::<f32>().ok())
            .map(|value| (480.0 - value.clamp(240.0, 480.0)) * STABLE_MAGIC_SCALE)
            .unwrap_or(DEFAULT_HIT_POSITION);
        let show_judgement_line = section
            .get("judgementline")
            .map(|value| value == "1")
            .unwrap_or(false);
        let keys_under_notes = section
            .get("keysunderNotes")
            .or_else(|| section.get("keysundernotes"))
            .map(|value| value == "1")
            .unwrap_or(false);

        let mut colours = vec![[0.0, 0.0, 0.0, 1.0]; key_count];
        for (index, colour) in colours.iter_mut().enumerate() {
            if let Some(value) = section.get(&format!("colour{}", index + 1)) {
                if let Some(parsed) = parse_colour(value) {
                    *colour = parsed;
                }
            }
        }

        let mut warnings = Vec::new();
        let mut missing_names = HashSet::new();
        let mut image_cache: HashMap<(PathBuf, ImageKind), usize> = HashMap::new();
        let mut images: Vec<AtlasImage> = Vec::new();
        let mut column_images: Vec<Vec<Option<usize>>> = Vec::new();

        for column in 0..key_count {
            let mut column_slots = Vec::new();

            for slot in Slot::all() {
                // A skin may list only some columns; osu! fills the rest with
                // its standard names (1 and 2 alternate, S is the middle).
                let fallback = slot.default_name(column, key_count);
                let name = section.get(&slot.config_key(column)).unwrap_or(&fallback);

                if name.trim().is_empty() || name.eq_ignore_ascii_case("blank") {
                    column_slots.push(None);
                    continue;
                }

                let Some(path) = resolve_image(folder, name) else {
                    if missing_names.insert(name.clone()) {
                        warnings.push(format!("skin image not found: {name}"));
                    }
                    column_slots.push(None);
                    continue;
                };

                let kind = if slot.is_body() {
                    ImageKind::BodyTexture
                } else {
                    ImageKind::Full
                };
                let cache_key = (path.clone(), kind);

                if let Some(index) = image_cache.get(&cache_key) {
                    column_slots.push(Some(*index));
                    continue;
                }

                let loaded = match kind {
                    ImageKind::Full => load_full_png(&path),
                    ImageKind::BodyTexture => load_body_texture(&path),
                    ImageKind::Hud => load_hud_png(&path),
                };

                match loaded {
                    Ok(image) => {
                        let index = images.len();
                        images.push(image);
                        image_cache.insert(cache_key, index);
                        column_slots.push(Some(index));
                    }
                    Err(error) => {
                        if missing_names.insert(name.clone()) {
                            warnings
                                .push(format!("skin image failed to decode ({name}): {error:#}"));
                        }
                        column_slots.push(None);
                    }
                }
            }

            column_images.push(column_slots);
        }

        let mut combo_indices = [None; 10];
        for digit in 0..10 {
            let name = format!("{combo_prefix}-{digit}");
            combo_indices[digit] = load_named_image(
                folder,
                &name,
                ImageKind::Hud,
                &mut images,
                &mut image_cache,
                &mut missing_names,
                &mut warnings,
            );
        }

        let mut judgement_indices = [None; 6];
        for (index, key) in [
            "hit300g", "hit300", "hit200", "hit100", "hit50", "hit0",
        ]
        .iter()
        .enumerate()
        {
            let fallback = format!("mania-{key}");
            let name = section.get(*key).map_or(fallback.as_str(), |value| value.as_str());
            if name.trim().is_empty() || name.eq_ignore_ascii_case("blank") {
                continue;
            }

            judgement_indices[index] = load_named_image(
                folder,
                name,
                ImageKind::Hud,
                &mut images,
                &mut image_cache,
                &mut missing_names,
                &mut warnings,
            );
        }

        // The hit-position artwork (the glowing line in osu!).
        let hint_name = section
            .get("stagehint")
            .map_or("mania-stage-hint", |value| value.as_str());
        let stage_hint_index = load_named_image(
            folder,
            hint_name,
            ImageKind::Full,
            &mut images,
            &mut image_cache,
            &mut missing_names,
            &mut warnings,
        );

        let mut score_indices = [None; 10];
        for digit in 0..10 {
            let name = format!("{score_prefix}-{digit}");
            score_indices[digit] = load_named_image(
                folder,
                &name,
                ImageKind::Hud,
                &mut images,
                &mut image_cache,
                &mut missing_names,
                &mut warnings,
            );
        }
        let score_comma = load_named_image(
            folder,
            &format!("{score_prefix}-comma"),
            ImageKind::Hud,
            &mut images,
            &mut image_cache,
            &mut missing_names,
            &mut warnings,
        );
        let score_dot = load_named_image(
            folder,
            &format!("{score_prefix}-dot"),
            ImageKind::Hud,
            &mut images,
            &mut image_cache,
            &mut missing_names,
            &mut warnings,
        );
        let score_percent = load_named_image(
            folder,
            &format!("{score_prefix}-percent"),
            ImageKind::Hud,
            &mut images,
            &mut image_cache,
            &mut missing_names,
            &mut warnings,
        );
        // Use the skin's own score-percent glyph. foxy2920's is a 750x17 bar;
        // right-aligning the whole accuracy string leaves the digits far to the
        // left of the bar, exactly as the skin editor renders it.
        let score_x = load_named_image(
            folder,
            &format!("{score_prefix}-x"),
            ImageKind::Hud,
            &mut images,
            &mut image_cache,
            &mut missing_names,
            &mut warnings,
        );

        if images.is_empty() {
            return Err(anyhow!("skin has no usable 4K mania images"));
        }

        let (atlas_width, atlas_height, pixels, regions) = pack_images(&images)?;
        let mut columns = Vec::with_capacity(key_count);

        for column_slots in column_images {
            let mut slots = [None; 6];
            for (slot_index, image_index) in column_slots.into_iter().enumerate() {
                slots[slot_index] = image_index.map(|index| regions[index]);
            }

            columns.push(SkinColumn {
                note: slots[0],
                head: slots[1],
                body: slots[2],
                tail: slots[3],
                key: slots[4],
                key_down: slots[5],
            });
        }

        let combo_digits = collect_digit_regions(combo_indices, &regions);
        let score_digits = collect_digit_regions(score_indices, &regions);

        let mut judgement_images = [None; 6];
        for (image, index) in judgement_images
            .iter_mut()
            .zip(judgement_indices.into_iter())
        {
            *image = index.map(|index| regions[index]);
        }

        let skin = Skin {
            columns,
            hit_position,
            column_widths,
            column_spacings,
            colours,
            show_judgement_line,
            keys_under_notes,
            combo_position,
            score_position,
            combo_overlap,
            combo_hold_colour,
            combo_digits,
            judgement_images,
            stage_hint: stage_hint_index.map(|index| regions[index]),
            hud_layout,
            score_overlap,
            score_digits,
            score_comma: score_comma.map(|index| regions[index]),
            score_dot: score_dot.map(|index| regions[index]),
            score_percent: score_percent.map(|index| regions[index]),
            score_x: score_x.map(|index| regions[index]),
            atlas_width,
            atlas_height,
        };
        let atlas = SkinAtlas {
            width: atlas_width,
            height: atlas_height,
            pixels,
        };

        Ok(LoadedSkin {
            skin,
            atlas,
            warnings,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn load_named_image(
    folder: &Path,
    name: &str,
    kind: ImageKind,
    images: &mut Vec<AtlasImage>,
    image_cache: &mut HashMap<(PathBuf, ImageKind), usize>,
    missing_names: &mut HashSet<String>,
    warnings: &mut Vec<String>,
) -> Option<usize> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("blank") {
        return None;
    }

    let Some(path) = resolve_image(folder, name) else {
        if missing_names.insert(name.to_owned()) {
            warnings.push(format!("skin image not found: {name}"));
        }
        return None;
    };

    let cache_key = (path.clone(), kind);
    if let Some(index) = image_cache.get(&cache_key) {
        return Some(*index);
    }

    let loaded = match kind {
        ImageKind::Full => load_full_png(&path),
        ImageKind::BodyTexture => load_body_texture(&path),
        ImageKind::Hud => load_hud_png(&path),
    };

    match loaded {
        Ok(image) => {
            let used: usize = images.iter().map(|image| image.rgba.len()).sum();
            if used.saturating_add(image.rgba.len()) > 128 * 1024 * 1024 { return None; }
            let index = images.len();
            images.push(image);
            image_cache.insert(cache_key, index);
            Some(index)
        }
        Err(error) => {
            if missing_names.insert(name.to_owned()) {
                warnings.push(format!("skin image failed to decode ({name}): {error:#}"));
            }
            None
        }
    }
}

fn collect_digit_regions(
    indices: [Option<usize>; 10],
    regions: &[SkinRegion],
) -> Option<[SkinRegion; 10]> {
    if !indices.iter().all(Option::is_some) {
        return None;
    }

    let mut digits = [regions[0]; 10];
    for (digit, index) in indices.into_iter().enumerate() {
        if let Some(index) = index {
            digits[digit] = regions[index];
        }
    }
    Some(digits)
}

/// Reads the lazer HUD layout that the skin editor writes as
/// `MainHUDComponents.json`. Only the score and accuracy counters are needed
/// here; combo and judgement use the stable values from `skin.ini`.
fn load_hud_layout(folder: &Path) -> Option<HudLayout> {
    let text = crate::content_safety::read_text(&folder.join("MainHUDComponents.json")).ok()?;
    let root = JsonValue::parse(&text)?;
    let components = root
        .get("DrawableInfo")?
        .get("global")?
        .as_array()?;

    let mut layout = HudLayout::default();
    for component in components {
        let Some(type_name) = component.get("Type").and_then(JsonValue::as_str) else {
            continue;
        };

        if type_name.starts_with("osu.Game.Skinning.LegacyScoreCounter") {
            layout.score = parse_hud_component(component, HudComponentLayout::default());
        } else if type_name.starts_with("osu.Game.Skinning.LegacyAccuracyCounter") {
            layout.accuracy = parse_hud_component(
                component,
                HudLayout::default().accuracy,
            );
        }
    }

    Some(layout)
}

fn parse_hud_component(value: &JsonValue, default: HudComponentLayout) -> HudComponentLayout {
    let number = |object: Option<&JsonValue>, key: &str, fallback: f64| {
        object
            .and_then(|value| value.get(key))
            .and_then(JsonValue::as_f64)
            .unwrap_or(fallback)
    };

    let scale = value.get("Scale");

    HudComponentLayout {
        scale: [
            number(scale, "x", default.scale[0] as f64) as f32,
            number(scale, "y", default.scale[1] as f64) as f32,
        ],
        accuracy_display: number(
            value.get("Settings"),
            "accuracy_display",
            default.accuracy_display as f64,
        ) as u32,
    }
}

#[derive(Clone, Debug)]
enum JsonValue {
    Null,
    Bool,
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn parse(input: &str) -> Option<Self> {
        let mut parser = JsonParser {
            bytes: input.as_bytes(),
            index: 0,
            depth: 0,
            nodes: 0,
        };
        let value = parser.parse_value()?;
        parser.skip_whitespace();
        if parser.index == parser.bytes.len() {
            Some(value)
        } else {
            None
        }
    }

    fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(entries) => entries
                .iter()
                .find(|(entry_key, _)| entry_key == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    index: usize,
    depth: usize,
    nodes: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_whitespace(&mut self) {
        while matches!(self.bytes.get(self.index), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.index += 1;
        }
    }

    fn parse_value(&mut self) -> Option<JsonValue> {
        if self.depth >= 32 || self.nodes >= 100_000 { return None; }
        self.depth += 1;
        self.nodes += 1;
        self.skip_whitespace();
        let value = match self.bytes.get(self.index)? {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.parse_literal("true", JsonValue::Bool),
            b'f' => self.parse_literal("false", JsonValue::Bool),
            b'n' => self.parse_literal("null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number().map(JsonValue::Number),
            _ => None,
        };
        self.depth -= 1;
        value
    }

    fn parse_literal(&mut self, literal: &str, value: JsonValue) -> Option<JsonValue> {
        if self.bytes.get(self.index..self.index + literal.len()) == Some(literal.as_bytes()) {
            self.index += literal.len();
            Some(value)
        } else {
            None
        }
    }

    fn parse_object(&mut self) -> Option<JsonValue> {
        self.index += 1;
        let mut entries = Vec::new();
        self.skip_whitespace();
        if self.bytes.get(self.index) == Some(&b'}') {
            self.index += 1;
            return Some(JsonValue::Object(entries));
        }

        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.bytes.get(self.index) != Some(&b':') {
                return None;
            }
            self.index += 1;
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_whitespace();
            match self.bytes.get(self.index)? {
                b',' => self.index += 1,
                b'}' => {
                    self.index += 1;
                    return Some(JsonValue::Object(entries));
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self) -> Option<JsonValue> {
        self.index += 1;
        let mut values = Vec::new();
        self.skip_whitespace();
        if self.bytes.get(self.index) == Some(&b']') {
            self.index += 1;
            return Some(JsonValue::Array(values));
        }

        loop {
            values.push(self.parse_value()?);
            self.skip_whitespace();
            match self.bytes.get(self.index)? {
                b',' => self.index += 1,
                b']' => {
                    self.index += 1;
                    return Some(JsonValue::Array(values));
                }
                _ => return None,
            }
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.bytes.get(self.index) != Some(&b'"') {
            return None;
        }
        self.index += 1;
        let mut value = String::new();

        while let Some(&byte) = self.bytes.get(self.index) {
            self.index += 1;
            match byte {
                b'"' => return Some(value),
                b'\\' => {
                    let escaped = *self.bytes.get(self.index)?;
                    self.index += 1;
                    match escaped {
                        b'"' => value.push('"'),
                        b'\\' => value.push('\\'),
                        b'/' => value.push('/'),
                        b'b' => value.push('\u{0008}'),
                        b'f' => value.push('\u{000c}'),
                        b'n' => value.push('\n'),
                        b'r' => value.push('\r'),
                        b't' => value.push('\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.index..self.index + 4)?;
                            let hex = std::str::from_utf8(hex).ok()?;
                            let code = u32::from_str_radix(hex, 16).ok()?;
                            value.push(char::from_u32(code)?);
                            self.index += 4;
                        }
                        _ => return None,
                    }
                }
                byte if byte < 0x80 => value.push(byte as char),
                _ => {
                    // The layout JSON is ASCII. Consume a UTF-8 continuation
                    // sequence rather than corrupting the parser if it is not.
                    let width = match byte {
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF7 => 4,
                        _ => return None,
                    };
                    let end = self.index + width - 1;
                    let slice = self.bytes.get(self.index - 1..end)?;
                    value.push_str(std::str::from_utf8(slice).ok()?);
                    self.index = end;
                }
            }
        }

        None
    }

    fn parse_number(&mut self) -> Option<f64> {
        let start = self.index;
        while matches!(
            self.bytes.get(self.index),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.index += 1;
        }
        std::str::from_utf8(self.bytes.get(start..self.index)?)
            .ok()?
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
    }
}

fn find_named_section(ini: &str, wanted: &str) -> Option<HashMap<String, String>> {
    let mut current: Option<HashMap<String, String>> = None;
    let mut in_wanted = false;

    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            if in_wanted {
                return current;
            }

            let header = &line[1..line.len() - 1];
            in_wanted = header.eq_ignore_ascii_case(wanted);
            current = if in_wanted {
                Some(HashMap::new())
            } else {
                None
            };
            continue;
        }

        if in_wanted {
            if let Some(section) = current.as_mut() {
                if let Some((key, value)) = line.split_once(':') {
                    section.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
                }
            }
        }
    }

    if in_wanted {
        current
    } else {
        None
    }
}

fn find_mania_section(ini: &str, key_count: usize) -> Option<HashMap<String, String>> {
    let mut sections = Vec::new();
    let mut current: Option<HashMap<String, String>> = None;

    for raw_line in ini.lines() {
        let line = raw_line.trim();

        if line.is_empty() || line.starts_with("//") {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            if let Some(section) = current.take() {
                sections.push(section);
            }

            let header = &line[1..line.len() - 1];
            current = if header.eq_ignore_ascii_case("Mania") {
                Some(HashMap::new())
            } else {
                None
            };
            continue;
        }

        if let Some(section) = current.as_mut() {
            if let Some((key, value)) = line.split_once(':') {
                section.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }
    }

    if let Some(section) = current {
        sections.push(section);
    }

    sections.into_iter().find(|section| {
        section
            .get("keys")
            .and_then(|value| value.parse::<usize>().ok())
            == Some(key_count)
    })
}

fn parse_array(
    section: &HashMap<String, String>,
    key: &str,
    count: usize,
    default: f32,
    scale: bool,
) -> Vec<f32> {
    let mut values = vec![default; count];

    if let Some(raw) = section.get(key) {
        for (index, part) in raw.split(',').take(count).enumerate() {
            let mut parsed = part.trim().parse::<f32>().unwrap_or(0.0);
            if scale {
                parsed *= STABLE_MAGIC_SCALE;
            }
            values[index] = parsed;
        }
    }

    values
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

fn resolve_image(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim().replace('\\', "/");
    if name.is_empty() || name.eq_ignore_ascii_case("blank") {
        return None;
    }

    let name_lower = name.to_ascii_lowercase();
    let mut file_names = Vec::new();
    if name_lower.ends_with(".png") {
        if !name_lower.contains("@2x") {
            file_names.push(format!("{}@2x.png", &name[..name.len() - 4]));
        }
        file_names.push(name.clone());
        if !name_lower.contains("-0") {
            file_names.push(format!("{}-0.png", &name[..name.len() - 4]));
        }
    } else {
        if !name_lower.contains("@2x") {
            file_names.push(format!("{name}@2x.png"));
        }
        file_names.push(format!("{name}.png"));
        file_names.push(name.clone());
        file_names.push(format!("{name}-0.png"));
    }

    for directory in [folder.to_path_buf(), folder.join("mania")] {
        for file_name in &file_names {
            if let Some(path) = crate::content_safety::image_asset(&directory, file_name) {
                return Some(path);
            }
        }
    }

    None
}

fn open_image(path: &Path) -> Result<image::RgbaImage> {
    crate::content_safety::read_image(path)
}

fn load_full_png(path: &Path) -> Result<AtlasImage> {
    let image = open_image(path)?;
    let (width, height) = image.dimensions();
    let high_resolution = path
        .file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with("@2x"));
    let aspect = height as f32 / width.max(1) as f32;

    // Thin sprites such as the 128x1 hold tail would otherwise filter against
    // the transparent atlas padding and all but disappear. Repeat rows so the
    // sampled strip has a stable solid interior; `aspect` preserves the
    // intended rendered height.
    let mut pixels = image.into_raw();
    let padded_height = if height < 4 { 4 } else { height };
    if padded_height != height {
        let stride = width as usize * 4;
        let mut padded = Vec::with_capacity(padded_height as usize * stride);
        for _ in 0..padded_height {
            padded.extend_from_slice(&pixels[..stride]);
        }
        pixels = padded;
    }

    Ok(AtlasImage {
        width,
        height: padded_height,
        logical_width: if high_resolution {
            width as f32 / 2.0
        } else {
            width as f32
        },
        logical_height: if high_resolution {
            height as f32 / 2.0
        } else {
            height as f32
        },
        aspect,
        body_fade_end_v: 0.0,
        rgba: pixels,
    })
}

/// Hold-body images in legacy mania skins can be extremely tall (the foxy2920
/// `LNB` images are 138x40000). Keep the actual PNG content - including its
/// horizontal soft edges and top alpha fade - but downscale the redundant
/// vertical resolution so it fits in the GPU atlas and stays cheap to sample.
fn load_hud_png(path: &Path) -> Result<AtlasImage> {
    let image = open_image(path)?;
    let high_resolution = path
        .file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with("@2x"));

    // Keep every pixel; only the on-screen (logical) size is halved for @2x.
    let scale = if high_resolution { 2.0 } else { 1.0 };
    let (width, height) = image.dimensions();

    Ok(AtlasImage {
        width,
        height,
        logical_width: width as f32 / scale,
        logical_height: height as f32 / scale,
        aspect: height as f32 / width.max(1) as f32,
        body_fade_end_v: 0.0,
        rgba: image.into_raw(),
    })
}

fn load_body_texture(path: &Path) -> Result<AtlasImage> {
    let image = open_image(path)?;
    let (source_width, source_height) = image.dimensions();
    let target_height = source_height.min(1024).max(1);

    let center_x = source_width / 2;
    let row_stride = source_width as usize * 4;
    let raw = image.as_raw();
    let mut fade_end_row = source_height;
    for y in 0..source_height {
        let alpha = raw[y as usize * row_stride + center_x as usize * 4 + 3];
        if alpha >= 250 {
            fade_end_row = y;
            break;
        }
    }
    let body_fade_end_v = if source_height > 0 {
        fade_end_row as f32 / source_height as f32
    } else {
        1.0
    };

    // Very tall (cascading) bodies keep their top rows at full detail: that is
    // more than a screen's worth. The logical height stays the source height.
    let tall = source_height >= source_width.saturating_mul(8) && source_height > 2048;
    let image = if tall {
        image::imageops::crop_imm(&image, 0, 0, source_width, 2048).to_image()
    } else if source_height > target_height {
        image::imageops::resize(
            &image,
            source_width,
            target_height,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    let (width, height) = image.dimensions();

    Ok(AtlasImage {
        width,
        height,
        logical_width: width as f32,
        logical_height: if tall { source_height as f32 } else { height as f32 },
        aspect: height as f32 / width.max(1) as f32,
        body_fade_end_v,
        rgba: image.into_raw(),
    })
}

fn pack_images(images: &[AtlasImage]) -> Result<(u32, u32, Vec<u8>, Vec<SkinRegion>)> {
    const PADDING: u32 = 2;
    const CANDIDATES: [(u32, u32); 6] = [
        (1024, 1024),
        (2048, 1024),
        (2048, 2048),
        (4096, 2048),
        (4096, 4096),
        (8192, 4096),
    ];

    for (atlas_width, atlas_height) in CANDIDATES {
        let Some(placements) = try_pack(images, atlas_width, atlas_height, PADDING) else {
            continue;
        };

        let mut pixels = vec![0u8; atlas_width as usize * atlas_height as usize * 4];
        let mut regions = Vec::with_capacity(images.len());

        for (image, &(x, y)) in images.iter().zip(placements.iter()) {
            let source_stride = image.width as usize * 4;
            let destination_stride = atlas_width as usize * 4;

            for row in 0..image.height as usize {
                let source_start = row * source_stride;
                let destination_start = (y as usize + row) * destination_stride + x as usize * 4;
                pixels[destination_start..destination_start + source_stride]
                    .copy_from_slice(&image.rgba[source_start..source_start + source_stride]);
            }

            regions.push(SkinRegion {
                uv: [
                    x as f32 / atlas_width as f32,
                    y as f32 / atlas_height as f32,
                    (x + image.width) as f32 / atlas_width as f32,
                    (y + image.height) as f32 / atlas_height as f32,
                ],
                logical_width: image.logical_width,
                logical_height: image.logical_height,
                aspect: image.aspect,
                body_fade_end_v: image.body_fade_end_v,
            });
        }

        return Ok((atlas_width, atlas_height, pixels, regions));
    }

    Err(anyhow!(
        "skin images do not fit in a supported texture atlas"
    ))
}

fn try_pack(
    images: &[AtlasImage],
    atlas_width: u32,
    atlas_height: u32,
    padding: u32,
) -> Option<Vec<(u32, u32)>> {
    let mut order: Vec<usize> = (0..images.len()).collect();
    order.sort_by_key(|index| std::cmp::Reverse(images[*index].height));

    let mut placements = vec![(0, 0); images.len()];
    let mut cursor_x = padding;
    let mut cursor_y = padding;
    let mut row_height = 0;

    for index in order {
        let image = &images[index];
        let right = cursor_x.checked_add(image.width)?;
        if right + padding > atlas_width {
            cursor_x = padding;
            cursor_y = cursor_y.checked_add(row_height)?.checked_add(padding)?;
            row_height = 0;
        }

        let bottom = cursor_y.checked_add(image.height)?;
        if cursor_x + image.width + padding > atlas_width || bottom + padding > atlas_height {
            return None;
        }

        placements[index] = (cursor_x, cursor_y);
        cursor_x += image.width + padding;
        row_height = row_height.max(image.height);
    }

    Some(placements)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_excessive_json_nesting_and_nonfinite_numbers() {
        let nested = format!("{}0{}", "[".repeat(100), "]".repeat(100));
        assert!(super::JsonValue::parse(&nested).is_none());
        assert!(super::JsonValue::parse("1e9999").is_none());
        assert!(super::JsonValue::parse("{\"scale\": [0.5, 1.0]}").is_some());
    }
    use super::*;

    #[test]
    fn loads_bundled_foxy2920_4k_skin() {
        let skin_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("skins")
            .join("foxy2920");
        let loaded = Skin::load(&skin_dir, 4).expect("load bundled foxy2920 4K skin");

        assert_eq!(loaded.skin.columns.len(), 4);
        assert!((loaded.skin.hit_position - 32.0).abs() < 1e-6);
        assert!(!loaded.skin.show_judgement_line);
        assert!(loaded.skin.keys_under_notes);
        assert!(loaded.skin.atlas_width >= 1024);
        assert!(loaded.skin.atlas_height >= 1024);
        assert_eq!(
            loaded.atlas.pixels.len(),
            (loaded.skin.atlas_width * loaded.skin.atlas_height * 4) as usize
        );
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!((loaded.skin.combo_position - 121.0 * 1.6).abs() < 1e-4);
        assert!((loaded.skin.score_position - 280.0 * 1.6).abs() < 1e-4);
        assert_eq!(loaded.skin.combo_overlap, 1.0);
        assert!(
            loaded.skin.combo_digits.is_some(),
            "combo glyphs should resolve from ComboPrefix"
        );
        assert!(
            loaded.skin.judgement_images.iter().all(Option::is_some),
            "all six 4K Hit* judgement images should resolve"
        );
        assert!((loaded.skin.hud_layout.score.scale[0] - 0.96).abs() < 1e-4);
        assert!((loaded.skin.hud_layout.accuracy.scale[0] - 0.576).abs() < 1e-4);
        assert!((loaded.skin.score_position - 280.0 * 1.6).abs() < 1e-4);
        assert!(loaded.skin.score_digits.is_some());
        assert!(loaded.skin.score_dot.is_some());
        assert!(loaded.skin.score_percent.is_some());
        assert!((loaded.skin.score_overlap - 10.0).abs() < 1e-4);

        for column in &loaded.skin.columns {
            assert!(column.note.is_some());
            assert!(column.head.is_some());
            assert!(column.body.is_some());
            assert!(column.tail.is_some());
            assert!(column.key.is_some());
            assert!(column.key_down.is_some());
        }

        let receptor = loaded.skin.columns[0].key.unwrap();
        assert!((receptor.logical_height - 187.5).abs() < 1e-3);
        let tail = loaded.skin.columns[0].tail.unwrap();
        assert!((tail.aspect - 1.0 / 128.0).abs() < 1e-6);
        let body = loaded.skin.columns[0].body.unwrap();
        assert!((body.aspect - 2048.0 / 138.0).abs() < 1e-4);
        assert!(
            (body.body_fade_end_v - 300.0 / 40000.0).abs() < 0.001,
            "unexpected LNB fade end: {}",
            body.body_fade_end_v
        );
    }

    #[test]
    fn loads_bundled_foxy2920_7k_skin() {
        let skin_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("skins")
            .join("foxy2920");
        let loaded = Skin::load(&skin_dir, 7).expect("load bundled foxy2920 7K skin");
        // StageHint: blank means no hit-position art at all.
        assert!(loaded.skin.stage_hint.is_none());

        assert_eq!(loaded.skin.columns.len(), 7);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!((loaded.skin.hit_position - 32.0).abs() < 1e-6);
        assert_eq!(loaded.skin.colours.len(), 7);
        assert!(loaded.skin.judgement_images.iter().all(Option::is_some));
        for column in &loaded.skin.columns {
            assert!(column.note.is_some());
            assert!(column.head.is_some());
            assert!(column.body.is_some());
            assert!(column.tail.is_some());
            assert!(column.key.is_some());
            assert!(column.key_down.is_some());
        }
    }
}
