//! Song-select composition; child of ui so all existing skin/font helpers apply.
use super::*;
use crate::song_select::{self, Browser};

pub fn build_song_browser(
    assets: &UiAssets, library: &Library, browser: &Browser, selected: (usize, usize),
    position: f64, volume: f64, width: f32, height: f32,
) -> UiFrame {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    // Background is a separate, persistent layer supplied by the main loop.
    let mut hotspots = Vec::new();
    ui.rect(24.0, 76.0, 680.0, 650.0, [0.0, 0.0, 0.0, 0.40]);
    draw_text(&mut ui, assets, &format!("SONGS  /  {} CHARTS", browser.rows.len()), 40.0, 24.0, 24.0, assets.active_text);
    if browser.rows.is_empty() {
        draw_text(&mut ui, assets, "NO MATCHING CHARTS", 60.0, 240.0, 26.0, assets.active_text);
        draw_text(&mut ui, assets, "Clear search or click the active key filter again.", 60.0, 284.0, 17.0, assets.inactive_text);
    }
    for (row, &(p, d)) in browser.rows.iter().skip(browser.first).take(song_select::ROWS).enumerate() {
        let Some(map) = library.difficulty(p, d) else { continue; };
        let y = 94.0 + row as f32 * 136.0;
        let card_width = 536.0 + 104.0 * browser.expansion((p, d));
        let picked = selected == (p, d);
        // Text-only cards: no cover, image placeholder or skin illustration.
        ui.rect(40.0, y, card_width, 108.0,
            if picked { [0.09, 0.17, 0.28, 0.94] } else { [0.04, 0.06, 0.10, 0.90] });
        if picked { ui.rect(40.0, y, 3.0, 108.0, [0.23, 0.65, 1.0, 1.0]); }
        let text_width = card_width - 28.0;
        for (label, dy, size, color) in [
            (clean_text(&map.title, 72), 9.0, 23.0, assets.active_text),
            (clean_text(&map.artist, 72), 38.0, 17.0, [0.86, 0.90, 0.96, 1.0]),
            (format!("BY {}  |  {}K  {}", clean_text(&map.creator, 32), map.keys, clean_text(&map.version, 36)),
                64.0, 14.0, [0.76, 0.82, 0.92, 1.0]),
        ] {
            draw_text(&mut ui, assets, &label, 52.0, y + dy,
                fit_text_size(assets, &label, text_width, size + 3.0).min(size), color);
        }
        if let Some(stars) = map.stars {
            draw_stars(&mut ui, stars, 54.0, y + 88.0);
        } else {
            draw_text(&mut ui, assets, "SR --", 54.0, y + 87.0, 13.0, assets.inactive_text);
        }
        hotspots.push(hotspot(&ui, UiAction::SelectChart(p, d), (40.0, y, card_width, 108.0)));
    }
    if browser.rows.len() > song_select::ROWS {
        let height = 514.0;
        let thumb = height * song_select::ROWS as f32 / browser.rows.len() as f32;
        let top = 94.0 + (height - thumb) * browser.first as f32 / (browser.rows.len() - song_select::ROWS) as f32;
        ui.rect(692.0, 94.0, 4.0, height, [1.0, 1.0, 1.0, 0.18]);
        ui.rect(692.0, top, 4.0, thumb, [1.0, 1.0, 1.0, 0.85]);
    }
    let search = (40.0, 654.0, 640.0, 54.0);
    ui.rect(search.0, search.1, search.2, search.3, [0.07, 0.10, 0.17, 0.94]);
    let query = if browser.query.is_empty() && !browser.searching { "SEARCH TITLE / ARTIST / MAPPER".into() }
        else { format!("SEARCH: {}{}", clean_text(&browser.query, 60), if browser.searching { "_" } else { "" }) };
    draw_text(&mut ui, assets, &query, 54.0, 670.0,
        fit_text_size(assets, &query, 610.0, 25.0).min(19.0), assets.active_text);
    hotspots.push(hotspot(&ui, UiAction::FocusSongSearch, search));

    ui.rect(752.0, 76.0, 590.0, 408.0, [0.0, 0.0, 0.0, 0.48]);
    draw_text(&mut ui, assets, if browser.chart_view { "CHART PREVIEW / AUTO" } else { "YOUR PLAYS" },
        770.0, 88.0, 20.0, assets.active_text);
    if browser.chart_view && !browser.rows.is_empty() {
        if let Some(detail) = browser.detail.as_ref().filter(|detail|
            library.difficulty(selected.0, selected.1).is_some_and(|map| map.map_id == detail.id)) {
            // The actual Foxy skin preview is composed by the gameplay-atlas
            // pass above this panel. Keep its transport and title unobstructed.
            let _ = detail;
        } else {
            draw_text_centered(&mut ui, assets, if browser.error.is_some() { "PREVIEW UNAVAILABLE" } else { "LOADING CHART..." },
                1047.0, 280.0, 20.0, assets.active_text);
        }
    }
    ui.rect(752.0, 496.0, 590.0, 96.0, [0.0, 0.0, 0.0, 0.62]);
    if let Some(map) = library.difficulty(selected.0, selected.1).filter(|_| !browser.rows.is_empty()) {
        let stars = map.stars.map_or_else(|| "--".into(), |stars| format!("{stars:.2}"));
        let hp = browser.detail.as_ref().map_or(map.hp, |detail| detail.hp);
        draw_text(&mut ui, assets, "MAP DETAILS", 768.0, 506.0, 15.0, assets.inactive_text);
        draw_text(&mut ui, assets, &format!("OD {:.1}   HP {:.1}   TIME {}   SR {}", map.overall_difficulty,
            hp, format_length(map.length_ms), stars), 768.0, 534.0, 20.0, assets.active_text);
        let label = browser.error.as_deref().unwrap_or("ENTER / PLAY TO START   -   WHEEL TO SCROLL");
        draw_text(&mut ui, assets, &truncate_text(label, 70), 768.0, 568.0, 12.0, assets.inactive_text);
    }
    for (keys, x) in [(4, 760.0), (7, 854.0)] {
        let area = (x, 614.0, 80.0, 52.0);
        draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, &format!("{keys}K"), browser.keys == Some(keys));
        hotspots.push(hotspot(&ui, UiAction::FilterKeys(keys), area));
    }
    // Deliberately reserve x=950..1200 for the requested future button.
    circle(&mut ui, 1297.0, 640.0, 30.0, [0.18, 0.32, 0.46, 0.95]);
    draw_text_centered(&mut ui, assets, if browser.chart_view { "PLAYS" } else { "VIEW" }, 1297.0, 632.0, 12.0, [1.0; 4]);
    hotspots.push(hotspot(&ui, UiAction::ToggleChartPreview, (1267.0, 610.0, 60.0, 60.0)));
    for (action, label, area) in [
        (UiAction::BackToMenu, "BACK", (760.0, 686.0, 150.0, 56.0)),
        (UiAction::StartSelected, "PLAY", (924.0, 686.0, 180.0, 56.0)),
        (UiAction::OpenModeSelect, "Mode", (1118.0, 686.0, 210.0, 56.0)),
    ] {
        draw_menu_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, action == UiAction::StartSelected);
        if action != UiAction::StartSelected || !browser.rows.is_empty() { hotspots.push(hotspot(&ui, action, area)); }
    }
    // Small triangle toggles transport; it is separate from the preview circle.
    draw_music_triangle(&mut ui);
    hotspots.push(hotspot(&ui, UiAction::ToggleMusicControls, (1286.0, 12.0, 46.0, 46.0)));
    if browser.transport {
        ui.rect(752.0, 120.0, 590.0, 94.0, [0.02, 0.04, 0.08, 0.98]);
        for (action, label, x, w) in [
            (UiAction::SeekSong(-5000), "-5S", 764.0, 70.0),
            (UiAction::ToggleSongPause, if browser.paused { "PLAY" } else { "PAUSE" }, 842.0, 96.0),
            (UiAction::SeekSong(5000), "+5S", 946.0, 70.0),
            (UiAction::MusicDown, "VOL -", 1024.0, 88.0),
            (UiAction::MusicUp, "VOL +", 1118.0, 88.0),
        ] {
            let area = (x, 130.0, w, 40.0);
            draw_accent_button(&mut ui, assets, area.0, area.1, area.2, area.3, label, false);
            hotspots.push(hotspot(&ui, action, area));
        }
        draw_text(&mut ui, assets, &format!("{:.0}%", volume * 100.0), 1222.0, 140.0, 18.0, assets.active_text);
        let length = library.difficulty(selected.0, selected.1).map_or(1.0, |map| map.length_ms.max(1) as f64);
        ui.rect(770.0, 188.0, 552.0, 5.0, [0.30, 0.34, 0.42, 1.0]);
        ui.rect(770.0, 188.0, 552.0 * (position / length).clamp(0.0, 1.0) as f32, 5.0, [0.3, 0.7, 1.0, 1.0]);
        for percent in 0..=100u8 {
            hotspots.push(hotspot(&ui, UiAction::SeekSongPercent(percent),
                (770.0 + percent as f32 * 5.52 - 2.76, 178.0, 5.52, 26.0)));
        }
    }
    UiFrame { scene: ui.into_scene(), hotspots }
}

pub fn add_browser_records(frame: &mut UiFrame, assets: &UiAssets, profiles: &Profiles,
    records: &[(usize, Record)], scroll: usize, transport: bool, width: f32, height: f32) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    if records.is_empty() {
        draw_text_centered(&mut ui, assets, "NO PLAYS ON THIS CHART YET", 1047.0, 286.0, 20.0, assets.inactive_text);
    }
    let first_y = if transport { 224.0 } else { 126.0 };
    for (row, (index, (owner, record))) in records.iter().enumerate().skip(scroll).take(if transport { 3 } else { 5 }).enumerate() {
        let area = (768.0, first_y + row as f32 * 68.0, 558.0, 60.0);
        ui.rect(area.0, area.1, area.2, area.3, [0.4, 0.6, 0.9, 0.14]);
        draw_avatar(&mut ui, assets, profiles, *owner, 774.0, area.1 + 6.0, 48.0);
        draw_text(&mut ui, assets, &clean_text(&profiles.list[*owner].name, 20), 838.0, area.1 + 5.0, 19.0, [1.0; 4]);
        draw_text(&mut ui, assets, &format!("{} {}{}", date_label(record.time), record.mods,
            if record.failed { " FAILED" } else { "" }), 838.0, area.1 + 34.0, 12.0, assets.inactive_text);
        draw_text(&mut ui, assets, &format!("{:07}  {:.2}%", record.score, record.accuracy * 100.0),
            1072.0, area.1 + 7.0, 17.0, [1.0; 4]);
        draw_text(&mut ui, assets, &format!("{}  {}X", record.rank, record.combo), 1072.0, area.1 + 34.0, 14.0, assets.active_text);
        frame.hotspots.push(hotspot(&ui, UiAction::ViewRecord(index), area));
    }
    frame.scene.textured.extend(ui.into_scene().textured);
}

pub fn add_browser_profile(frame: &mut UiFrame, assets: &UiAssets, profiles: &Profiles, width: f32, height: f32) {
    let mut ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
    let area = (752.0, 10.0, 300.0, 56.0);
    ui.rect(area.0, area.1, area.2, area.3, [0.0, 0.0, 0.0, 0.65]);
    draw_avatar(&mut ui, assets, profiles, profiles.active, 758.0, 14.0, 48.0);
    let name = clean_text(&profiles.current().name, 20);
    let size = fit_text_size(assets, &name, 222.0, 30.0).min(20.0);
    draw_text(&mut ui, assets, &name, 816.0, 26.0, size, [1.0; 4]);
    frame.hotspots.push(hotspot(&ui, UiAction::OpenProfiles, area));
    frame.scene.textured.extend(ui.into_scene().textured);
}

fn circle(ui: &mut Ui, x: f32, y: f32, radius: f32, color: [f32; 4]) {
    for row in -(radius as i32)..radius as i32 {
        let half = (radius * radius - (row as f32 + 0.5).powi(2)).max(0.0).sqrt();
        ui.rect(x - half, y + row as f32, half * 2.0, 1.0, color);
    }
}

fn draw_music_triangle(ui: &mut Ui) {
    // Standalone right-pointing triangle: white outline, purple centre, no
    // circular backing. Two nested silhouettes keep a consistent ~2 px edge.
    for (left, top, wide, tall, color) in [
        (1297.0, 17.0, 29.0, 36.0, [1.0; 4]),
        (1299.0, 21.0, 23.0, 28.0, [0.62, 0.24, 0.90, 1.0]),
    ] {
        for row in 0..tall as i32 {
            let distance = ((row as f32 + 0.5) / tall * 2.0 - 1.0).abs();
            ui.rect(left, top + row as f32, wide * (1.0 - distance), 1.0, color);
        }
    }
}

fn draw_stars(ui: &mut Ui, rating: f64, x: f32, y: f32) {
    // Draw a row of real star silhouettes. Clip each fill horizontally, so e.g.
    // 0.25/0.50/0.79 are genuinely quarter/half/79%-filled, not rounded icons.
    let count = (rating.ceil() as usize).clamp(1, 20);
    for index in 0..count {
        let fill = song_select::star_fill(rating, index);
        let x = x + index as f32 * 17.0;
        let points: Vec<_> = (0..10).map(|i| {
            let angle = i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
            let radius = if i % 2 == 0 { 7.5 } else { 3.3 };
            (8.0 + angle.cos() * radius, 8.0 + angle.sin() * radius)
        }).collect();
        for row in 0..16 {
            let sy = row as f32 + 0.5;
            let mut cuts = Vec::new();
            for i in 0..10 {
                let (a, b) = (points[i], points[(i + 1) % 10]);
                if (a.1 <= sy && b.1 > sy) || (b.1 <= sy && a.1 > sy) {
                    cuts.push(a.0 + (sy - a.1) * (b.0 - a.0) / (b.1 - a.1));
                }
            }
            cuts.sort_by(f32::total_cmp);
            for pair in cuts.chunks_exact(2) {
                ui.rect(x + pair[0], y + row as f32, pair[1] - pair[0], 1.0, [0.22, 0.27, 0.34, 1.0]);
                let end = pair[1].min(16.0 * fill);
                if end > pair[0] { ui.rect(x + pair[0], y + row as f32, end - pair[0], 1.0, [0.23, 0.65, 1.0, 1.0]); }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_triangle_is_purple_with_white_outline_and_no_circle() {
        let mut ui = Ui::new(1366.0, 768.0, BASE_WIDTH, BASE_HEIGHT, None);
        draw_music_triangle(&mut ui);
        let scene = ui.into_scene();
        assert!(scene.textured.is_empty());
        assert!(scene.colored.iter().any(|v| v.color == [1.0; 4]));
        assert!(scene.colored.iter().any(|v| v.color == [0.62, 0.24, 0.90, 1.0]));
        assert!(scene.colored.iter().all(|v| v.color == [1.0; 4] || v.color == [0.62, 0.24, 0.90, 1.0]));
        for vertex in scene.colored {
            let x = (vertex.position[0] + 1.0) * BASE_WIDTH * 0.5;
            let y = (1.0 - vertex.position[1]) * BASE_HEIGHT * 0.5;
            assert!((1296.99..=1326.01).contains(&x));
            assert!((16.99..=53.01).contains(&y));
        }
    }

    #[test]
    fn pause_sliders_offer_every_percent_including_zero_and_one_hundred() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let frame = build_pause(&assets, 0.55, 0.79, 1366.0, 768.0);
        for action in [UiAction::VolumeSet as fn(u8) -> UiAction, UiAction::BrightnessSet] {
            for percent in 0..=100 {
                let hit = frame.hotspots.iter().find(|h| h.action == action(percent)).unwrap();
                let (x, y) = (hit.x + hit.width * 0.5, hit.y + hit.height * 0.5);
                assert_eq!(frame.hotspots.iter().filter(|h| h.contains(x, y)).count(), 1);
            }
        }
    }

    #[test]
    fn browser_targets_scale_hover_independently_and_leave_future_button_space() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let profiles = Profiles::load(None, "");
        let library = Library::load_bundled();
        let mut browser = Browser::default();
        let selected = browser.rebuild(&library, (0, 0)).unwrap();
        assert!(browser.rows.len() >= 2);
        browser.set_hover_at(Some(browser.rows[0]), std::time::Instant::now() - std::time::Duration::from_secs(1));
        for (width, height) in [(640.0, 480.0), (1024.0, 768.0), (1280.0, 720.0),
            (1366.0, 768.0), (1920.0, 1080.0), (2560.0, 1080.0)] {
            let scale = (width / BASE_WIDTH).min(height / BASE_HEIGHT);
            let mut frame = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, width, height);
            add_browser_records(&mut frame, &assets, &profiles, &[], 0, false, width, height);
            add_browser_profile(&mut frame, &assets, &profiles, width, height);
            let cards: Vec<_> = frame.hotspots.iter().filter(|h| matches!(h.action, UiAction::SelectChart(..))).collect();
            assert!((cards[0].width - 640.0 * scale).abs() < 0.001);
            for card in &cards[1..] { assert!((card.width - 536.0 * scale).abs() < 0.001); }
            for action in [UiAction::FocusSongSearch, UiAction::FilterKeys(4), UiAction::FilterKeys(7),
                UiAction::ToggleChartPreview, UiAction::ToggleMusicControls, UiAction::StartSelected,
                UiAction::OpenModeSelect, UiAction::OpenProfiles, UiAction::BackToMenu] {
                assert!(frame.hotspots.iter().any(|h| h.action == action), "{action:?}");
            }
            let ui = Ui::new(width, height, BASE_WIDTH, BASE_HEIGHT, Some(assets.white.uv));
            let reserved = hotspot(&ui, UiAction::OpenLibrary, (950.0, 610.0, 250.0, 60.0));
            for a in &frame.hotspots {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.width <= width + 0.01 && a.y + a.height <= height + 0.01);
                assert!(!(a.x < reserved.x + reserved.width && a.x + a.width > reserved.x
                    && a.y < reserved.y + reserved.height && a.y + a.height > reserved.y));
                for b in &frame.hotspots {
                    if std::ptr::eq(a, b) { continue; }
                    assert!(!(a.x < b.x + b.width - 0.01 && a.x + a.width > b.x + 0.01
                        && a.y < b.y + b.height - 0.01 && a.y + a.height > b.y + 0.01), "{:?} / {:?}", a.action, b.action);
                }
            }
        }
        browser.query = "unique-no-matching-map".into(); browser.rebuild(&library, selected);
        let frame = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, 1366.0, 768.0);
        assert!(!frame.hotspots.iter().any(|h| matches!(h.action, UiAction::StartSelected | UiAction::SelectChart(..))));
        browser.transport = true;
        let frame = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, 1366.0, 768.0);
        for action in [UiAction::SeekSong(-5000), UiAction::SeekSong(5000), UiAction::ToggleSongPause,
            UiAction::MusicDown, UiAction::MusicUp, UiAction::SeekSongPercent(79)] {
            assert!(frame.hotspots.iter().any(|h| h.action == action));
        }
    }

    #[test]
    fn song_cards_use_only_panels_text_and_stars_without_cover_images_or_placeholders() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let library = Library::load_bundled();
        let mut browser = Browser::default();
        let selected = browser.rebuild(&library, (0, 0)).unwrap();
        let frame = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, 1366.0, 768.0);
        let allowed: Vec<_> = std::iter::once(assets.white.uv).chain(assets.font.glyphs.values()
            .filter_map(|glyph| glyph.image.as_ref().map(|image| image.uv))).collect();
        for quad in frame.scene.textured.chunks_exact(6) {
            // Button artwork outside the song-card zone is permitted. Actual
            // cards must remain text/stars/solid geometry even with all art loaded.
            if !quad.iter().all(|v| {
                let x = (v.position[0] + 1.0) * BASE_WIDTH * 0.5;
                let y = (1.0 - v.position[1]) * BASE_HEIGHT * 0.5;
                (39.99..=680.01).contains(&x) && (93.99..=610.01).contains(&y)
            }) { continue; }
            assert!(allowed.iter().any(|uv| quad.iter().all(|v|
                v.uv[0] >= uv[0] && v.uv[0] <= uv[2] && v.uv[1] >= uv[1] && v.uv[1] <= uv[3])));
        }
    }

    #[test]
    fn background_is_separate_and_foreground_zero_opacity_does_not_blacken_it() {
        let skin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skins/foxy2920");
        let assets = UiAssets::build(&skin, None, &[]).unwrap();
        let library = Library::load_bundled();
        let mut browser = Browser::default();
        let selected = browser.rebuild(&library, (0, 0)).unwrap();
        let background = build_gameplay_background(&assets, 0.55, 1366.0, 768.0);
        let original: Vec<_> = background.textured.iter().map(|v| v.color).collect();
        let mut frame = build_song_browser(&assets, &library, &browser, selected, 0.0, 0.55, 1366.0, 768.0);
        fade_scene(&mut frame.scene, 0.0);
        assert!(frame.scene.textured.iter().all(|v| v.color[3] == 0.0));
        assert_eq!(original, background.textured.iter().map(|v| v.color).collect::<Vec<_>>());
        assert!(background.textured.iter().all(|v| v.color[3] == 1.0));
        let profiles = Profiles::load(None, "");
        for frame in [build_main_menu(&assets, &library, false, 1.0, 1366.0, 768.0),
            build_settings(&assets, &crate::Settings::default(), 1366.0, 768.0),
            build_mode_select(&assets, false, 1.0, 1366.0, 768.0),
            build_library_settings(&assets, None, "Ready", None, true, 1366.0, 768.0),
            build_keybinds(&assets, &crate::Settings::default(), None, None, 1366.0, 768.0),
            build_profiles(&assets, &profiles, None, 1366.0, 768.0),
            build_skin_prompt(&assets, "test", 1366.0, 768.0)] {
            // Every legacy menu starts with exactly wallpaper + full-screen dim.
            assert!(frame.scene.textured.len() > 12);
            for quad in frame.scene.textured[..12].chunks_exact(6) {
                assert!(quad.iter().all(|v| v.position[0].abs() == 1.0 && v.position[1].abs() == 1.0));
            }
        }
    }
}
