//! Simple low-GPU mania scene builder.
//!
//! Coloured geometry is emitted for the lane backgrounds, pressed-key
//! overlays, and fallback notes. When a legacy mania skin is loaded, note,
//! hold, and key pieces are emitted as textured quads referencing one atlas.
//! The renderer still uses one render pass; there is no full-screen shader
//! pass, MSAA, post-processing, or particle work.

use oztapm_engine::hit_result::HitResult;
use oztapm_engine::mania_beatmap::ManiaBeatmap;
use oztapm_engine::mania_objects::ManiaObject;
use oztapm_engine::mania_play::RuntimeObject;
use oztapm_engine::mania_scroll::compute_scroll_time;

use crate::skin::{HudComponentLayout, Skin, SkinRegion, DEFAULT_HIT_POSITION};

pub const HIT_POSITION_FROM_BOTTOM: f32 = 0.15;
const BASE_COLUMN_WIDTH: f32 = 80.0;
const BASE_PLAYFIELD_HEIGHT: f32 = 768.0;
/// The legacy body piece scales the hold-body image to at least this many
/// local playfield units. Combined with the LNB PNG's top alpha fade, that
/// produces the visible faded tail seen in osu!lazer/stable.
const LEGACY_BODY_SCALE_BASE: f32 = 32_800.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
}

impl Vertex {
    pub const ATTRIBUTES: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x4
    ];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkinVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl SkinVertex {
    pub const ATTRIBUTES: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x4
    ];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct JudgementVisual {
    pub result: HitResult,
    pub time: f64,
}

pub struct SceneInput<'a> {
    pub upscroll: bool,
    pub beatmap: &'a ManiaBeatmap,
    pub runtime_objects: &'a [RuntimeObject],
    pub current_time: f64,
    pub scroll_speed: f64,
    pub pressed_columns: &'a [i32],
    pub width: f32,
    pub height: f32,
    pub skin: Option<&'a Skin>,
    pub combo: i32,
    pub combo_change_time: Option<f64>,
    pub hold_active: bool,
    pub judgement: Option<JudgementVisual>,
    pub score: i64,
    pub accuracy: f64,
    /// Song progress from 0 to 1.
    pub progress: f32,
}

pub struct Scene {
    pub colored: Vec<Vertex>,
    pub textured: Vec<SkinVertex>,
}

pub fn build_scene(input: &SceneInput<'_>) -> Scene {
    build_scene_inner(input, None)
}

/// Reuse the actual gameplay skin, geometry and scroll-speed conversion, but
/// derive autoplay visuals directly from time (so backwards seeking is safe).
/// There is no play state, scoring, HUD or replay writer in this path.
pub fn build_chart_preview(
    detail: &crate::song_select::ChartDetail, time: f64, speed: f64,
    upscroll: bool, skin: &Skin, transport: bool, width: f32, height: f32,
) -> Scene {
    let pressed: Vec<_> = detail.visible_notes(time, 0.0).iter()
        .filter(|note| note.start <= time && note.end + 75.0 >= time)
        .map(|note| note.column as i32).collect();
    let input = SceneInput { upscroll, beatmap: &detail.beatmap, runtime_objects: &[],
        current_time: time, scroll_speed: speed, pressed_columns: &pressed,
        width: 1024.0, height: 768.0, skin: Some(skin), combo: 0,
        combo_change_time: None, hold_active: false, judgement: None,
        score: 0, accuracy: 0.0, progress: 0.0 };
    let mut scene = build_scene_inner(&input, Some(&detail.prefix_end));
    let top = if transport { 224.0 } else { 124.0 };
    let panel_height = 474.0 - top;
    let scale = (558.0_f32 / 1024.0).min(panel_height / 768.0);
    let (w, h) = (1024.0 * scale, 768.0 * scale);
    let (left, top) = (1047.0 - w * 0.5, top + (panel_height - h) * 0.5);
    let window_scale = (width / 1366.0).min(height / 768.0);
    let (ox, oy) = ((width - 1366.0 * window_scale) * 0.5, (height - 768.0 * window_scale) * 0.5);
    let remap = |p: [f32; 2]| [
        (ox + (left + (p[0] + 1.0) * w * 0.5) * window_scale) / width * 2.0 - 1.0,
        1.0 - (oy + (top + (1.0 - p[1]) * h * 0.5) * window_scale) / height * 2.0,
    ];
    for vertex in &mut scene.colored {
        vertex.position = remap(vertex.position.map(|v| v.clamp(-1.0, 1.0)));
    }
    // Clip sprite quads with UV interpolation, including mirrored upscroll
    // holds; never let off-screen note art spill into the transport or details.
    for quad in scene.textured.chunks_exact_mut(6) {
        let (a, b) = (quad[0], quad[2]);
        for vertex in quad {
            for axis in 0..2 {
                let clipped = vertex.position[axis].clamp(-1.0, 1.0);
                let span = b.position[axis] - a.position[axis];
                if span.abs() > f32::EPSILON {
                    vertex.uv[axis] = a.uv[axis] + (clipped - a.position[axis]) / span * (b.uv[axis] - a.uv[axis]);
                }
                vertex.position[axis] = clipped;
            }
            vertex.position = remap(vertex.position);
        }
    }
    scene
}

fn build_scene_inner(input: &SceneInput<'_>, preview_ends: Option<&[f64]>) -> Scene {
    let mut colored = Vec::with_capacity(4096);
    let mut textured = Vec::with_capacity(4096);

    if input.width <= 0.0 || input.height <= 0.0 {
        return Scene { colored, textured };
    }

    let total_columns = input.beatmap.total_columns();
    if total_columns <= 0 {
        return Scene { colored, textured };
    }

    let layouts = column_layouts(input);
    if layouts.is_empty() {
        return Scene { colored, textured };
    }

    let stage_left = layouts[0].0;
    let stage_right = layouts
        .last()
        .map(|(x, width)| x + width)
        .unwrap_or(stage_left);
    let (hit_y, playfield_top, playfield_bottom, time_range) = playfield_geometry(input);

    // Lane backgrounds.
    for (index, (x, width)) in layouts.iter().enumerate() {
        let fallback = if index % 2 == 0 {
            [0.055, 0.060, 0.075, 1.0]
        } else {
            [0.065, 0.070, 0.085, 1.0]
        };
        let color = input
            .skin
            .and_then(|skin| skin.colours.get(index).copied())
            .unwrap_or(fallback);

        push_rect(
            &mut colored,
            *x,
            0.0,
            *x + *width,
            input.height,
            color,
            input.width,
            input.height,
        );
    }

    // Lane separators are part of the fallback theme. Skins provide their own
    // columns and spacings.
    if input.skin.is_none() {
        for (index, (x, width)) in layouts.iter().enumerate() {
            if index == 0 {
                continue;
            }

            push_rect(
                &mut colored,
                *x - 0.5,
                0.0,
                *x + 0.5,
                input.height,
                [0.20, 0.22, 0.28, 0.65],
                input.width,
                input.height,
            );

            let _ = width;
        }
    }

    // Pressed key area overlays. Kept behind the notes and hit line. When a
    // skin supplies key images, those are drawn instead.
    if input.skin.is_none() {
        for &pressed_column in input.pressed_columns {
            if let Some((x, width)) = layouts.get(pressed_column.max(0) as usize) {
                push_rect(
                    &mut colored,
                    *x,
                    hit_y,
                    *x + *width,
                    input.height,
                    [0.35, 0.62, 0.95, 0.10],
                    input.width,
                    input.height,
                );
            }
        }
    }

    // Judgement line and hit position. With a skin loaded, draw only what the
    // skin provides: a missing or `blank` StageHint draws nothing.
    if input.skin.is_none_or(|skin| skin.show_judgement_line) {
        push_rect(
            &mut colored,
            stage_left,
            hit_y - 1.0,
            stage_right,
            hit_y + 1.0,
            [0.90, 0.93, 1.0, 0.85],
            input.width,
            input.height,
        );
    }

    match input.skin {
        Some(skin) => {
            if let Some(region) = skin.stage_hint {
                let scale = (stage_right - stage_left) / region.logical_width.max(1.0);
                let half = (region.logical_height * scale * 0.5).min(input.height * 0.04) * 0.55;
                push_textured_rect_uv(
                    &mut textured,
                    stage_left,
                    hit_y - half,
                    stage_right,
                    hit_y + half,
                    region.uv,
                    [1.0; 4],
                    input.width,
                    input.height,
                );
            }
        }
        // Built-in theme, used only when no skin is loaded.
        None => {
            for (half, alpha) in [(9.0, 0.12), (5.0, 0.30), (1.5, 0.95)] {
                push_rect(
                    &mut colored,
                    stage_left,
                    hit_y - half,
                    stage_right,
                    hit_y + half,
                    [0.65, 0.92, 1.0, alpha],
                    input.width,
                    input.height,
                );
            }
        }
    }

    let note_height = (input.height * 0.022).max(8.0);
    let mut column_colors = [[0.0f32; 4]; 8];
    for (index, color) in column_colors.iter_mut().enumerate() {
        *color = column_color(index);
    }

    let keys_under_notes = input.skin.is_some_and(|skin| skin.keys_under_notes);

    if let Some(skin) = input.skin {
        if keys_under_notes {
            draw_skin_keys(&mut textured, input, skin, &layouts, playfield_bottom);
        }
    }

    let objects = &input.beatmap.hit_objects;
    let (first, end) = if let Some(ends) = preview_ends {
        (ends.partition_point(|end| *end < input.current_time - 120.0),
            objects.partition_point(|object| object.start_time() <= input.current_time + time_range + 200.0))
    } else { (0, objects.len()) };
    for (offset, object) in objects[first.min(end)..end].iter().enumerate() {
        let object_index = first + offset;
        if preview_ends.is_some() && object.end_time() < input.current_time { continue; }
        if input
            .runtime_objects
            .get(object_index)
            .is_some_and(|runtime| object_is_finished(runtime, input.current_time))
        {
            continue;
        }

        let column_index = object.column().max(0) as usize;
        let Some(&(column_x, column_width)) = layouts.get(column_index) else {
            continue;
        };

        let color = column_colors[column_index % column_colors.len()];
        let note_left = column_x + column_width * 0.08;
        let note_right = column_x + column_width * 0.92;
        let skin_column = input.skin.and_then(|skin| skin.columns.get(column_index));

        match object {
            ManiaObject::Note(note) => {
                let y = time_to_y(
                    note.start_time - input.current_time,
                    hit_y,
                    playfield_top,
                    time_range,
                );

                if let Some(region) = skin_column.and_then(|column| column.note) {
                    let height = skin_image_height(column_width, region);
                    if y < playfield_top || y - height > playfield_bottom {
                        continue;
                    }
                    push_textured_rect(
                        &mut textured,
                        column_x,
                        y - height,
                        column_x + column_width,
                        y,
                        region,
                        [1.0, 1.0, 1.0, 1.0],
                        input.width,
                        input.height,
                    );
                    continue;
                }

                if y < playfield_top || y - note_height > playfield_bottom {
                    continue;
                }

                // lazer's mania notes are anchored by their bottom edge at the
                // judgement position, not by their centre.
                push_rect(
                    &mut colored,
                    note_left,
                    y - note_height,
                    note_right,
                    y,
                    color,
                    input.width,
                    input.height,
                );
            }
            ManiaObject::Hold(hold) => {
                let head_y = time_to_y(
                    hold.start_time - input.current_time,
                    hit_y,
                    playfield_top,
                    time_range,
                );
                let tail_y = time_to_y(
                    hold.end_time() - input.current_time,
                    hit_y,
                    playfield_top,
                    time_range,
                );

                // Once the head is hit, keep the hold's hit position pinned to
                // the judgement line. The body shrinks against the line until
                // the tail reaches it, matching how a lazer mania hold is
                // masked while held. Without this, the head/body visibly passes
                // through the hit line even though the hold is being hit and
                // counted.
                let head_locked = (preview_ends.is_some() && input.current_time >= hold.start_time)
                    || input
                    .runtime_objects
                    .get(object_index)
                    .is_some_and(|runtime| match runtime {
                        RuntimeObject::Hold(hold_runtime) => {
                            hold_runtime.head.is_hit()
                                && input.current_time >= hold.start_time
                                && !hold_runtime.top.is_judged()
                        }
                        RuntimeObject::Note(_) => false,
                    });

                if let Some(skin_column) = skin_column {
                    if let (Some(head_region), Some(body_region), Some(tail_region)) =
                        (skin_column.head, skin_column.body, skin_column.tail)
                    {
                        let drawn_head_y = if head_locked { hit_y } else { head_y };
                        let head_height = skin_image_height(column_width, head_region);
                        let tail_height = skin_image_height(column_width, tail_region);

                        // Skip holds that are entirely outside the visible
                        // playfield. This is important because the scene is
                        // supplied every future hold in the map, not only the
                        // ones currently on screen.
                        if drawn_head_y < playfield_top || tail_y - tail_height > playfield_bottom {
                            continue;
                        }

                        // The body runs between the cap centres, so it sits
                        // half-way under both caps (matching lazer's body-piece
                        // placement). Each cap is bottom-anchored at its time.
                        let body_top = tail_y - tail_height * 0.5;
                        let body_bottom = drawn_head_y - head_height * 0.5;

                        if body_bottom > body_top {
                            let playfield_scale = (input.width / 1024.0).min(input.height / 768.0);
                            let fade_end = body_region.body_fade_end_v.clamp(0.0, 1.0);
                            let full_fade_height =
                                fade_end * LEGACY_BODY_SCALE_BASE * playfield_scale;
                            let body_length = body_bottom - body_top;
                            let [u0, v0, u1, v1] = body_region.uv;

                            let tall = body_region.logical_height > 2048.0
                                && body_region.logical_height >= body_region.logical_width * 8.0;
                            if tall {
                                // Anchored at the tail and cropped, never stretched,
                                // so the pattern falls at the same speed as the notes.
                                let cover = LEGACY_BODY_SCALE_BASE * playfield_scale * 2048.0
                                    / body_region.logical_height;
                                let split = body_top + body_length.min(cover);
                                let v_end = v0 + (v1 - v0) * (body_length / cover).min(1.0);
                                push_textured_rect_uv(&mut textured, column_x, body_top,
                                    column_x + column_width, split, [u0, v0, u1, v_end],
                                    [1.0; 4], input.width, input.height);
                                if body_bottom > split {
                                    push_textured_rect_uv(&mut textured, column_x, split,
                                        column_x + column_width, body_bottom,
                                        [u0, v1 - (v1 - v0) * 0.01, u1, v1],
                                        [1.0; 4], input.width, input.height);
                                }
                            } else if full_fade_height <= 0.0 || fade_end >= 0.999 {
                                push_textured_rect_uv(
                                    &mut textured,
                                    column_x,
                                    body_top,
                                    column_x + column_width,
                                    body_bottom,
                                    [u0, v0, u1, v1],
                                    [1.0, 1.0, 1.0, 1.0],
                                    input.width,
                                    input.height,
                                );
                            } else if body_length > full_fade_height {
                                let fade_v = v0 + (v1 - v0) * fade_end;
                                push_textured_rect_uv(
                                    &mut textured,
                                    column_x,
                                    body_top,
                                    column_x + column_width,
                                    body_top + full_fade_height,
                                    [u0, v0, u1, fade_v],
                                    [1.0, 1.0, 1.0, 1.0],
                                    input.width,
                                    input.height,
                                );
                                push_textured_rect_uv(
                                    &mut textured,
                                    column_x,
                                    body_top + full_fade_height,
                                    column_x + column_width,
                                    body_bottom,
                                    [u0, fade_v, u1, v1],
                                    [1.0, 1.0, 1.0, 1.0],
                                    input.width,
                                    input.height,
                                );
                            } else {
                                // The whole visible body lies inside the LNB's
                                // top fade, so only use the matching top slice.
                                let v_end =
                                    v0 + (v1 - v0) * fade_end * (body_length / full_fade_height);
                                push_textured_rect_uv(
                                    &mut textured,
                                    column_x,
                                    body_top,
                                    column_x + column_width,
                                    body_bottom,
                                    [u0, v0, u1, v_end],
                                    [1.0, 1.0, 1.0, 1.0],
                                    input.width,
                                    input.height,
                                );
                            }
                        }

                        for (region, height, y) in [
                            (tail_region, tail_height, tail_y),
                            (head_region, head_height, drawn_head_y),
                        ] {
                            push_textured_rect(
                                &mut textured,
                                column_x,
                                y - height,
                                column_x + column_width,
                                y,
                                region,
                                [1.0, 1.0, 1.0, 1.0],
                                input.width,
                                input.height,
                            );
                        }

                        continue;
                    }
                }

                let drawn_head_y = if head_locked { hit_y } else { head_y };
                if drawn_head_y < playfield_top || tail_y - note_height > playfield_bottom {
                    continue;
                }

                // Body first, then the opaque head and tail caps. Caps are
                // bottom-anchored at their hit times, and the body runs between
                // the cap centres.
                let body_top = tail_y - note_height * 0.5;
                let body_bottom = drawn_head_y - note_height * 0.5;

                if body_bottom > body_top {
                    push_rect(
                        &mut colored,
                        column_x + column_width * 0.20,
                        body_top,
                        column_x + column_width * 0.80,
                        body_bottom,
                        [color[0] * 0.52, color[1] * 0.52, color[2] * 0.58, 0.90],
                        input.width,
                        input.height,
                    );
                }

                for y in [drawn_head_y, tail_y] {
                    if y < 0.0 || y - note_height > input.height {
                        continue;
                    }

                    push_rect(
                        &mut colored,
                        note_left,
                        y - note_height,
                        note_right,
                        y,
                        color,
                        input.width,
                        input.height,
                    );
                }
            }
        }
    }

    if let Some(skin) = input.skin {
        if !keys_under_notes {
            draw_skin_keys(&mut textured, input, skin, &layouts, playfield_bottom);
        }
    }

    // Reflect only playfield geometry, after its normal culling/hold masking.
    // Timing, column mapping and judgement stay exactly the same. HUD glyphs
    // are added afterwards so they remain upright.
    if input.upscroll {
        for vertex in &mut colored { vertex.position[1] = -vertex.position[1]; }
        for vertex in &mut textured { vertex.position[1] = -vertex.position[1]; }
    }

    if preview_ends.is_some() { return Scene { colored, textured }; }

    // The progress indicator is screen UI, not part of the scrolling field.
    let (top, bottom) = (input.height * 0.35, input.height * 0.65);
    let (left, right) = (input.width * 0.008, input.width * 0.013);
    let filled = top + (bottom - top) * input.progress;
    push_rect(&mut colored, left, top, right, bottom, [1.0, 1.0, 1.0, 0.18], input.width, input.height);
    push_rect(&mut colored, left, top, right, filled, [1.0, 1.0, 1.0, 0.9], input.width, input.height);

    if let Some(skin) = input.skin {
        let stage_center = (stage_left + stage_right) * 0.5;
        let stage_scale = (input.width / 1024.0).min(input.height / 768.0);
        draw_judgement(
            &mut textured,
            input,
            skin,
            stage_center,
            playfield_top,
            stage_scale,
        );
        draw_combo(
            &mut textured,
            input,
            skin,
            stage_center,
            playfield_top,
            stage_scale,
        );
        draw_score_hud(&mut textured, input, skin);
    }

    Scene { colored, textured }
}

/// Mirrors the osu! Skin Studio mania preview's `ty()` timing.
fn judgement_animation(age: f32) -> (f32, f32) {
    let lerp = |from: f32, to: f32, start: f32, duration: f32| {
        from + (to - from) * ((age - start) / duration).clamp(0.0, 1.0)
    };

    let alpha = if age < 20.0 {
        age / 20.0
    } else if age < 180.0 {
        1.0
    } else {
        (1.0 - (age - 180.0) / 40.0).max(0.0)
    };

    let size = if age < 40.0 {
        lerp(0.8, 1.0, 0.0, 40.0)
    } else if age < 80.0 {
        lerp(0.85, 0.7, 40.0, 40.0)
    } else if age < 180.0 {
        0.7
    } else {
        lerp(0.7, 0.4, 180.0, 40.0)
    };

    (alpha, size)
}

fn draw_judgement(
    vertices: &mut Vec<SkinVertex>,
    input: &SceneInput<'_>,
    skin: &Skin,
    stage_center: f32,
    playfield_top: f32,
    stage_scale: f32,
) {
    let Some(judgement) = input.judgement else {
        return;
    };

    // All gameplay clocks (and the result's raw_time) are already in ms.
    let age = (input.current_time - judgement.time) as f32;
    if !(0.0..220.0).contains(&age) {
        return;
    }

    let index = match judgement.result {
        HitResult::Perfect => 0,
        HitResult::Great => 1,
        HitResult::Good => 2,
        HitResult::Ok => 3,
        HitResult::Meh => 4,
        HitResult::Miss => 5,
        _ => return,
    };
    let Some(region) = skin.judgement_images[index] else {
        return;
    };

    let (alpha, size) = judgement_animation(age);
    let center_y = hud_y(input, playfield_top + skin.score_position * stage_scale);
    let width = region.logical_width * size * stage_scale;
    let height = region.logical_height * size * stage_scale;

    push_textured_rect_uv(
        vertices,
        stage_center - width * 0.5,
        center_y - height * 0.5,
        stage_center + width * 0.5,
        center_y + height * 0.5,
        region.uv,
        [1.0, 1.0, 1.0, alpha],
        input.width,
        input.height,
    );
}

fn draw_combo(
    vertices: &mut Vec<SkinVertex>,
    input: &SceneInput<'_>,
    skin: &Skin,
    stage_center: f32,
    playfield_top: f32,
    stage_scale: f32,
) {
    if input.combo <= 0 {
        return;
    }
    let Some(digits) = skin.combo_digits else {
        return;
    };

    let age = input
        .combo_change_time
        .map(|time| (input.current_time - time).max(0.0) as f32)
        .unwrap_or(300.0);

    let fade = (1.0 - (age / 300.0).min(1.0)).powi(2);
    let stretch = 1.0 + 0.4 * fade;
    let alpha = (0.4 + age / 200.0).min(1.0);
    let mut colour = if input.hold_active {
        skin.combo_hold_colour
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    colour[3] *= alpha;

    let text = input.combo.to_string();
    let overlap = skin.combo_overlap;
    let total_width = text
        .chars()
        .filter_map(|character| character.to_digit(10))
        .map(|digit| digits[digit as usize].logical_width)
        .sum::<f32>()
        - overlap * (text.len().saturating_sub(1) as f32);

    let center_y = hud_y(input, playfield_top + skin.combo_position * stage_scale);
    let mut cursor = stage_center - total_width * stage_scale * 0.5;

    for character in text.chars() {
        let Some(digit) = character.to_digit(10) else {
            continue;
        };
        let region = digits[digit as usize];
        let width = region.logical_width * stage_scale;
        let height = region.logical_height * stretch * stage_scale;
        push_textured_rect_uv(
            vertices,
            cursor,
            center_y - height * 0.5,
            cursor + width,
            center_y + height * 0.5,
            region.uv,
            colour,
            input.width,
            input.height,
        );
        cursor += (region.logical_width - overlap) * stage_scale;
    }
}

fn hud_y(input: &SceneInput<'_>, downscroll_y: f32) -> f32 {
    if input.upscroll { input.height - downscroll_y } else { downscroll_y }
}

fn draw_score_hud(vertices: &mut Vec<SkinVertex>, input: &SceneInput<'_>, skin: &Skin) {
    // Ported from the current Skin Studio mania preview: both counters are
    // right-aligned to the same screen edge (6 units in the 480-high base),
    // with vertical centres derived from the score glyph height. The accuracy
    // string includes the skin's own score-percent glyph; foxy2920's percent is
    // a wide bar, so its digits naturally sit to the left of the bar.
    let Some(score_digits) = skin.score_digits else {
        return;
    };
    let digit_height = score_digits[0].logical_height;
    let ui_scale = input.height / 768.0;
    let right = input.width - 6.0 * (input.height / 480.0);
    let score_center_y = digit_height * 0.48 + 2.0 * 1.6;
    let accuracy_center_y = digit_height * 1.248 + 4.0 * 1.6;

    let score_text = format!("{:06}", input.score.max(0));
    let accuracy_text = format_accuracy(input.accuracy);
    let _accuracy_display = skin.hud_layout.accuracy.accuracy_display;

    draw_hud_text(
        vertices,
        input,
        skin,
        &score_text,
        &skin.hud_layout.score,
        right,
        score_center_y,
        ui_scale,
    );
    draw_hud_text(
        vertices,
        input,
        skin,
        &accuracy_text,
        &skin.hud_layout.accuracy,
        right,
        accuracy_center_y,
        ui_scale,
    );
}

fn format_accuracy(accuracy: f64) -> String {
    // OsuFrameworkExtensions.FormatAccuracy floors to four decimal places
    // before formatting with two percent decimals, so 99.99999% must not round
    // up to 100.00%.
    let accuracy = accuracy.clamp(0.0, 1.0);
    let floored = (accuracy * 10_000.0).floor() / 10_000.0;
    format!("{:.2}%", floored * 100.0)
}

fn score_glyph(skin: &Skin, character: char) -> Option<SkinRegion> {
    match character {
        '0'..='9' => skin
            .score_digits
            .map(|digits| digits[character.to_digit(10).unwrap_or(0) as usize]),
        ',' => skin.score_comma,
        '.' => skin.score_dot,
        '%' => skin.score_percent,
        'x' => skin.score_x,
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_hud_text(
    vertices: &mut Vec<SkinVertex>,
    input: &SceneInput<'_>,
    skin: &Skin,
    text: &str,
    component: &HudComponentLayout,
    right: f32,
    center_y: f32,
    ui_scale: f32,
) {
    let glyph_scale_x = component.scale[0] * ui_scale;
    let glyph_scale_y = component.scale[1] * ui_scale;
    let overlap = skin.score_overlap * glyph_scale_x;

    let mut total_width = 0.0;
    for character in text.chars() {
        let Some(region) = score_glyph(skin, character) else {
            return;
        };
        total_width += (region.logical_width * glyph_scale_x - overlap).max(0.0);
    }

    let mut cursor = right - total_width;
    for character in text.chars() {
        let Some(region) = score_glyph(skin, character) else {
            return;
        };
        let width = region.logical_width * glyph_scale_x;
        let height = region.logical_height * glyph_scale_y;
        push_textured_rect_uv(
            vertices,
            cursor,
            center_y - height * 0.5,
            cursor + width,
            center_y + height * 0.5,
            region.uv,
            [1.0, 1.0, 1.0, 1.0],
            input.width,
            input.height,
        );
        cursor += (region.logical_width * glyph_scale_x - overlap).max(0.0);
    }
}

fn draw_skin_keys(
    textured: &mut Vec<SkinVertex>,
    input: &SceneInput<'_>,
    skin: &Skin,
    layouts: &[(f32, f32)],
    playfield_bottom: f32,
) {
    for (index, (x, width)) in layouts.iter().enumerate() {
        let Some(column) = skin.columns.get(index) else {
            continue;
        };

        let pressed = input.pressed_columns.contains(&(index as i32));
        let region = if pressed {
            column.key_down.or(column.key)
        } else {
            column.key
        };
        let Some(region) = region else {
            continue;
        };

        // Legacy key images are forced to the column width but keep the
        // texture's logical (@2x-aware) height. That horizontal stretch is what
        // turns foxy2920's 150x375 receptor artwork into round circles.
        let playfield_scale = (input.width / 1024.0).min(input.height / 768.0);
        let key_height = region.logical_height * playfield_scale;
        // The visible legacy key area is the full-column one, anchored to the
        // bottom of the playfield. (The underlay proxy in lazer is not the
        // visible receptor ring.) That places the round receptor around the
        // note centre, while the note bottom is on the actual hidden hit line.
        let bottom = playfield_bottom;

        push_textured_rect(
            textured,
            *x,
            bottom - key_height,
            *x + *width,
            bottom,
            region,
            [1.0, 1.0, 1.0, 1.0],
            input.width,
            input.height,
        );
    }
}

fn playfield_geometry(input: &SceneInput<'_>) -> (f32, f32, f32, f64) {
    if let Some(skin) = input.skin {
        let scale = (input.width / 1024.0).min(input.height / 768.0);
        let playfield_height = 768.0 * scale;
        let playfield_top = (input.height - playfield_height) * 0.5;
        let playfield_bottom = playfield_top + playfield_height;
        let hit_y = playfield_top + (768.0 - skin.hit_position) * scale;
        let default_span = 768.0 - DEFAULT_HIT_POSITION;
        let span = (768.0 - skin.hit_position).max(1.0);
        let time_scale = span / default_span;

        (
            hit_y,
            playfield_top,
            playfield_bottom,
            compute_scroll_time(input.scroll_speed).max(1.0) * time_scale as f64,
        )
    } else {
        (
            input.height * (1.0 - HIT_POSITION_FROM_BOTTOM),
            0.0,
            input.height,
            compute_scroll_time(input.scroll_speed).max(1.0),
        )
    }
}

fn column_layouts(input: &SceneInput<'_>) -> Vec<(f32, f32)> {
    if let Some(skin) = input.skin {
        return skin_column_layouts(input, skin);
    }

    let total_columns = input.beatmap.total_columns();
    let stages = &input.beatmap.stages;
    if total_columns <= 0 || stages.is_empty() {
        return Vec::new();
    }

    let base_column_width = input.height * (BASE_COLUMN_WIDTH / BASE_PLAYFIELD_HEIGHT);
    let base_gap = if stages.len() > 1 {
        base_column_width * 0.45
    } else {
        0.0
    };

    let base_total_width =
        base_column_width * total_columns as f32 + base_gap * stages.len().saturating_sub(1) as f32;
    let scale = (input.width * 0.92 / base_total_width).min(1.0);
    let column_width = base_column_width * scale;
    let gap = base_gap * scale;
    let total_width = base_total_width * scale;

    let mut x = (input.width - total_width) * 0.5;
    let mut layouts = Vec::with_capacity(total_columns as usize);

    for stage in stages {
        for _ in 0..stage.columns {
            layouts.push((x, column_width));
            x += column_width;
        }

        x += gap;
    }

    layouts
}

fn skin_column_layouts(input: &SceneInput<'_>, skin: &Skin) -> Vec<(f32, f32)> {
    let total_columns = input.beatmap.total_columns() as usize;
    if total_columns == 0 {
        return Vec::new();
    }

    let stage_scale = (input.width / 1024.0).min(input.height / 768.0);
    let mut widths = Vec::with_capacity(total_columns);
    let mut gaps = Vec::with_capacity(total_columns.saturating_sub(1));
    let mut column_index = 0usize;

    for (stage_index, stage) in input.beatmap.stages.iter().enumerate() {
        let stage_columns = stage.columns.max(0) as usize;

        for local_index in 0..stage_columns {
            let width = skin
                .column_widths
                .get(column_index)
                .copied()
                .unwrap_or(30.0 * 1.6);
            widths.push(width);
            column_index += 1;

            if local_index + 1 < stage_columns {
                let gap = skin
                    .column_spacings
                    .get(column_index.saturating_sub(1))
                    .copied()
                    .unwrap_or(0.0);
                gaps.push(gap);
            }
        }

        if stage_index + 1 < input.beatmap.stages.len() {
            let stage_gap = widths.last().copied().unwrap_or(30.0 * 1.6) * 0.45;
            gaps.push(stage_gap);
        }
    }

    if widths.len() < total_columns {
        while widths.len() < total_columns {
            widths.push(30.0 * 1.6);
        }
    }

    let base_total_width: f32 = widths.iter().sum::<f32>() + gaps.iter().sum::<f32>();
    let fit = (input.width * 0.96 / (base_total_width * stage_scale)).min(1.0);
    let scale = stage_scale * fit;
    let total_width = base_total_width * scale;
    let mut x = (input.width - total_width) * 0.5;
    let mut layouts = Vec::with_capacity(total_columns);

    for (index, width) in widths.iter().enumerate() {
        let scaled_width = *width * scale;
        layouts.push((x, scaled_width));
        x += scaled_width;

        if let Some(gap) = gaps.get(index) {
            x += *gap * scale;
        }
    }

    layouts
}

fn skin_image_height(column_width: f32, region: SkinRegion) -> f32 {
    column_width * region.aspect
}

fn time_to_y(time_offset: f64, hit_y: f32, playfield_top: f32, time_range: f64) -> f32 {
    hit_y - (time_offset as f32 / time_range as f32) * (hit_y - playfield_top)
}

#[cfg(test)]
mod upscroll_tests {
    use super::*;

    fn preview_fixture(keys: usize) -> (crate::song_select::ChartDetail, crate::skin::LoadedSkin) {
        let mut map = crate::load_game_source(None, None).unwrap().beatmap;
        map.stages[0].columns = keys as i32;
        let notes: Vec<_> = map.hit_objects.iter().map(|object| crate::song_select::PreviewNote {
            start: object.start_time(), end: object.end_time(), column: object.column() as usize }).collect();
        let mut last: f64 = 0.0;
        let prefix_end: Vec<_> = notes.iter().map(|note| { last = last.max(note.end); last }).collect();
        let detail = crate::song_select::ChartDetail { id: "test-preview".into(), keys,
            stars: 1.0, hp: 5.0, notes, prefix_end, middle: last * 0.5, end: last, beatmap: map };
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        (detail, Skin::load(&folder, keys).unwrap())
    }

    #[test]
    fn preview_uses_foxy_sprites_configured_speed_and_stays_bounded_with_transport_open() {
        for keys in [4, 7] {
            let (detail, loaded) = preview_fixture(keys);
            for (width, height) in [(640.0_f32, 480.0_f32), (1366.0, 768.0), (2560.0, 1080.0)] {
                let k = (width / 1366.0).min(height / 768.0);
                let (ox, oy) = ((width - 1366.0 * k) * 0.5, (height - 768.0 * k) * 0.5);
                for transport in [false, true] { for upscroll in [false, true] {
                    let preview = build_chart_preview(&detail, 900.0, 29.0, upscroll,
                        &loaded.skin, transport, width, height);
                    assert!(!preview.colored.is_empty());
                    assert!(!preview.textured.is_empty(), "must use Foxy sprite atlas, not fallback geometry");
                    let positions: Vec<_> = preview.colored.iter().map(|v| v.position)
                        .chain(preview.textured.iter().map(|v| v.position)).collect();
                    for p in positions {
                        let x = ((p[0] + 1.0) * width * 0.5 - ox) / k;
                        let y = ((1.0 - p[1]) * height * 0.5 - oy) / k;
                        assert!((751.99..=1342.01).contains(&x), "x={x}");
                        assert!(y >= (if transport { 224.0 } else { 124.0 }) - 0.01 && y <= 474.01, "y={y}");
                    }
                    assert!(preview.textured.iter().all(|v| v.uv.iter().all(|n| n.is_finite() && *n >= 0.0 && *n <= 1.0)));
                } }
            }
            let slow = build_chart_preview(&detail, 900.0, 20.0, false, &loaded.skin, false, 1366.0, 768.0);
            let fast = build_chart_preview(&detail, 900.0, 29.0, false, &loaded.skin, false, 1366.0, 768.0);
            let positions = |scene: &Scene| scene.textured.iter().map(|v| v.position).collect::<Vec<_>>();
            assert_ne!(positions(&slow), positions(&fast));
            let before = build_chart_preview(&detail, 3100.0, 29.0, false, &loaded.skin, false, 1366.0, 768.0);
            let _forward = build_chart_preview(&detail, 7500.0, 29.0, false, &loaded.skin, false, 1366.0, 768.0);
            let back = build_chart_preview(&detail, 3100.0, 29.0, false, &loaded.skin, false, 1366.0, 768.0);
            assert_eq!(bytemuck::cast_slice::<_, u8>(&before.textured), bytemuck::cast_slice::<_, u8>(&back.textured));
        }
    }

    #[test]
    fn preview_shares_gameplay_scroll_geometry_but_omits_all_hud_and_scoring() {
        let (detail, loaded) = preview_fixture(4);
        let mut input = SceneInput { upscroll: false, beatmap: &detail.beatmap, runtime_objects: &[],
            current_time: 3100.0, scroll_speed: 29.0, pressed_columns: &[0],
            width: 1024.0, height: 768.0, skin: Some(&loaded.skin), combo: 0,
            combo_change_time: None, hold_active: false, judgement: None,
            score: 0, accuracy: 0.0, progress: 0.0 };
        let geometry = playfield_geometry(&input);
        assert!((geometry.3 - compute_scroll_time(29.0)
            * f64::from((768.0 - loaded.skin.hit_position) / (768.0 - DEFAULT_HIT_POSITION))).abs() < 0.001);
        let preview = build_scene_inner(&input, Some(&detail.prefix_end));
        input.score = 123456; input.accuracy = 0.79; input.combo = 123;
        input.progress = 0.50; input.judgement = Some(JudgementVisual { result: HitResult::Great, time: 3100.0 });
        let changed_hud = build_scene_inner(&input, Some(&detail.prefix_end));
        assert_eq!(bytemuck::cast_slice::<_, u8>(&preview.textured), bytemuck::cast_slice::<_, u8>(&changed_hud.textured));
        assert_eq!(bytemuck::cast_slice::<_, u8>(&preview.colored), bytemuck::cast_slice::<_, u8>(&changed_hud.colored));
        let gameplay = build_scene(&input);
        assert!(gameplay.colored.len() > preview.colored.len());
        assert!(gameplay.textured.len() > preview.textured.len());
    }

    #[test]
    fn notes_holds_and_receptors_mirror_but_hud_stays_upright() {
        for columns in [4, 7] {
            verify_direction(columns);
        }
    }

    fn verify_direction(columns: usize) {
        let mut game = crate::load_game_source(None, None).unwrap();
        game.beatmap.stages[0].columns = columns as i32;
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let loaded = Skin::load(&folder, columns).unwrap();
        for skin in [None, Some(&loaded.skin)] {
            // Covers approaching notes, a hold, and its pinned held head.
            let mut state = oztapm_engine::mania_play::ManiaPlayState::new(game.beatmap.clone());
            state.press(0, 3000.0);
            let mut input = SceneInput {
                upscroll: false,
                beatmap: &game.beatmap,
                runtime_objects: state.objects(),
                current_time: 3100.0,
                scroll_speed: 29.0,
                pressed_columns: &[0],
                width: 1366.0,
                height: 768.0,
                skin,
                combo: 0,
                combo_change_time: None,
                hold_active: true,
                judgement: None,
                score: 1234,
                accuracy: 0.99,
                progress: 0.3,
            };
            let down = build_scene(&input);
            input.upscroll = true;
            let up = build_scene(&input);
            assert_eq!(down.colored.len(), up.colored.len());
            assert_eq!(down.textured.len(), up.textured.len());
            // The last 12 coloured vertices are the unmirrored progress bar.
            let field_count = down.colored.len() - 12;
            for (a, b) in down.colored.iter().zip(&up.colored).take(field_count) {
                assert_eq!(a.position[0], b.position[0]);
                assert_eq!(a.position[1], -b.position[1]);
            }
            for (a, b) in down.colored[field_count..].iter().zip(&up.colored[field_count..]) {
                assert_eq!(a.position, b.position);
            }
            let mut mirrored = 0;
            let mut upright = 0;
            for (a, b) in down.textured.iter().zip(&up.textured) {
                assert_eq!(a.uv, b.uv);
                assert_eq!(a.position[0], b.position[0]);
                if a.position[1] == -b.position[1] { mirrored += 1; }
                else { assert_eq!(a.position[1], b.position[1]); upright += 1; }
            }
            if skin.is_some() {
                assert!(mirrored > 0, "skinned notes and keys must reverse");
                assert!(upright > 0, "score and accuracy must not be flipped");
            }
            let up_hit_y = hud_y(&input, playfield_geometry(&input).0);
            assert!(up_hit_y < input.height * 0.5, "upscroll receptor is near the top");
            let down_hit_y = playfield_geometry(&input).0;
            let earlier = input.height - time_to_y(300.0, down_hit_y, 0.0, 1000.0);
            let later = input.height - time_to_y(100.0, down_hit_y, 0.0, 1000.0);
            assert!(later < earlier, "approaching notes move upward");
        }
    }
}

fn object_is_finished(runtime: &RuntimeObject, current_time: f64) -> bool {
    match runtime {
        RuntimeObject::Note(note) => note.state.raw_time.is_some_and(|time| time <= current_time),
        RuntimeObject::Hold(hold) => hold.top.raw_time.is_some_and(|time| time <= current_time),
    }
}

fn column_color(column: usize) -> [f32; 4] {
    const COLORS: [[f32; 3]; 4] = [
        [0.72, 0.88, 1.00],
        [0.64, 0.82, 1.00],
        [0.78, 0.80, 1.00],
        [0.60, 0.90, 0.94],
    ];

    let base = COLORS[column % COLORS.len()];
    [base[0], base[1], base[2], 1.0]
}

#[allow(clippy::too_many_arguments)]
fn push_rect(
    vertices: &mut Vec<Vertex>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: [f32; 4],
    width: f32,
    height: f32,
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let left = x0.clamp(0.0, width);
    let right = x1.clamp(0.0, width);
    let top = y0.clamp(0.0, height);
    let bottom = y1.clamp(0.0, height);

    if right <= left || bottom <= top {
        return;
    }

    let nx0 = left / width * 2.0 - 1.0;
    let nx1 = right / width * 2.0 - 1.0;
    let ny0 = 1.0 - top / height * 2.0;
    let ny1 = 1.0 - bottom / height * 2.0;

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

    vertices.extend_from_slice(&[
        top_left,
        bottom_left,
        bottom_right,
        top_left,
        bottom_right,
        top_right,
    ]);
}

#[allow(clippy::too_many_arguments)]
fn push_textured_rect(
    vertices: &mut Vec<SkinVertex>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    region: SkinRegion,
    color: [f32; 4],
    width: f32,
    height: f32,
) {
    push_textured_rect_uv(vertices, x0, y0, x1, y1, region.uv, color, width, height);
}

#[allow(clippy::too_many_arguments)]
fn push_textured_rect_uv(
    vertices: &mut Vec<SkinVertex>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    uv: [f32; 4],
    color: [f32; 4],
    width: f32,
    height: f32,
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let nx0 = x0 / width * 2.0 - 1.0;
    let nx1 = x1 / width * 2.0 - 1.0;
    let ny0 = 1.0 - y0 / height * 2.0;
    let ny1 = 1.0 - y1 / height * 2.0;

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

    vertices.extend_from_slice(&[
        top_left,
        bottom_left,
        bottom_right,
        top_left,
        bottom_right,
        top_right,
    ]);
}
