# OZtapM Rust engine port

This is a **separate Rust port of OZtapM's gameplay engine**. The C# OZtapM project is the source of truth and is left untouched.

The target is **osu!lazer gameplay parity**: for the supported rulesets, hits, misses, holds, judgement, scoring, and mods must behave like the lazer engine. Lazer's menus, editor, multiplayer, and unrelated shell are not the port target. OZtapM's own additions (the `foxy2920` skin, Auto mode, scroll speed, DT/HT speed controls, gameplay background brightness, resolution, and input/aspect settings) are required on top.

This is not mini-osu and does not reuse mini-osu code. The port is being built directly from the C# `osu.Game` ruleset/scoring implementation so the gameplay mechanism stays the same.

## Ready-to-run Windows build

The repository includes a ready-to-run Windows x64 build at `oztapm.exe` plus the bundled `assets/maps` and `skins/foxy2920` folders. On another Windows PC, download the repository ZIP, extract it, and run `oztapm.exe`; Rust and the .NET SDK are not required. The app's own settings, imported maps, and imported skins are stored under `%LOCALAPPDATA%\OZtapM` (with an automatic portable fallback if that is not writable) and never in `%APPDATA%\osu`.

## Current progress

Ported layers:

- `HitResult` and its combo/accuracy/hit/basic/tick/bonus predicates.
- `DifficultyRange` and `IBeatmapDifficultyInfo.DifficultyRange` math.
- `HitWindows` trait and `EmptyHitWindows`.
- `OsuHitWindows` (standard), `TaikoHitWindows`, `ManiaHitWindows`, and `DefaultHitWindows`.
- Mania `SpeedMultiplier`, `DifficultyMultiplier`, `ClassicModActive`, `ScoreV2Active`, and `IsConvert` branches.
- `ControlPointInfo` and the timing/difficulty/effect/sample control points, including legacy lookups and redundancy rules.
- Legacy beatmap decoding for `[General]`, `[Metadata]`, `[Difficulty]`, `[Events]`, `[TimingPoints]`, and raw `[HitObjects]` retention. This includes the v4 timing offset, pending-point merge order, sample bank/volume handling, breaks/background extraction, and difficulty clamps.

- Legacy hit-object parsing for circles, spinners, BMS/mania holds, and sliders: combo flags/offsets, coordinate rounding/clamping, offsets, spinner/hold durations, custom sample banks, layered samples, node samples, and fallback sample conversion.
- Slider path conversion and geometry: `PathControlPoint`/`PathType`, legacy path-string conversion, implicit segments, perfect-curve rules, expected-distance shortening/lengthening, and the `PathApproximator` linear/B-spline/Bezier/Catmull/circular-arc math used by OZtapM's osu-framework dependency.
- Hit-object `ApplyDefaults`: Kiai, slider velocity/duration, generate-ticks, stable start-time ordering, and break-triggered new combos.
- Sample application from legacy sample control points, including slider node sample times and bank/volume/custom-bank resolution.
- The legacy decoder now inserts parsed objects into `Beatmap.hit_objects`; raw hit-object lines are kept as lossless diagnostic data.
- Native-mania beatmap conversion: `ManiaBeatmapConverter`, columns from x, single/dual-stage definitions, note/hold conversion, native sliders as sliding holds, and Mania object defaults/nested hold head-tail-body structure.
- Mania hit windows and `TailNote` release-offset lenience are wired into converted objects.
- Mania autoplay replay generation (`ManiaAutoGenerator`/`ManiaReplayFrame`): exact hold release timing, note release-delay/next-object behavior, grouped frames, and frame-state lookup.
- The generated autoplay input is available as per-column frame actions and is used by the native client.
- Mania judgement state (`ManiaPlayState`): note/head/tail/body result rules, hit windows, note lock, force-misses for skipped earlier objects, hold start/release state, tail release lenience and result capping, automatic misses, and autoplay replay feeding.
- Manual press/release methods and autoplay both feed the same `ManiaPlayState`; the client uses it to hide judged objects and supports live Auto/Play switching.
- Mania scoring state (`ManiaScoreState`): result application order, combo/highest combo, Perfect/Great/Good/Ok/Meh base values with Mania's 305/300 values, accuracy, Mania combo-score factor, progress-based total score, and Mania X-rank override.
- Mania health state (`ManiaHealthState`): the legacy `HpMultiplierNormal` simulation (including breaks and hold head/tail max results), result-specific health changes for notes and hold parts, Mania's head/tail miss penalty, zero-drain behavior, the fail threshold, and `No Fail` / `Sudden Death` / `Perfect` fail rules.
- Gameplay mods (`GameplayMods`): rate adjustment within lazer's 0.50x–2.00x range (DT/NC 1.5x, HT/DC 0.75x), custom rate, fail-mod validation, and mod labels.
- The client applies new health results incrementally as they are judged, displays `HP` in the title, and freezes the playfield at zero health. A genuine health failure opens a dedicated **FAILED** screen using the active skin's `fail-background` with **Retry** and **Back to Menu** controls; the regular results screen is only shown after all notes are judged. Retry restarts with a fresh four-second intro. It also accepts mods/rate via `--mods`, `--rate`, and the individual mod flags, and updates the rate live with `,` / `.`.
- Skin-based stable results screen (`results.rs`): when a map completes or fails, the client loads the active skin's `ranking-panel`, grade art, score font, max-combo/accuracy labels and ranking graph at their stable layout positions. Foxy2920 has no mania hit-count labels, so the exact default stable mania labels are bundled as embedded PNGs; the screen falls back to a text-only results layout if the skin has no stable results art. Results art is loaded lazily into a 2048x1024 atlas only when the results screen appears.
- In-gameplay skin HUD (`skin.rs`/`scene.rs`): combo and judgement follow the osu! Skin Studio mania preview; score and accuracy follow the current Skin Studio HUD renderer. The 4K `ComboPosition` places the combo counter at the column centre and `ScorePosition` places the latest hit judgement. Combo glyphs come from `[Fonts] ComboPrefix` with `ComboOverlap`, `ColourHold` tint while a hold is active, and the preview's 300 ms pop/fade. Judgements use the 4K `Hit300g`/`Hit300`/`Hit200`/`Hit100`/`Hit50`/`Hit0` images for the actual result, with the preview's 220 ms alpha/scale timing. Score and accuracy are right-aligned to the screen top-right using the editor's 6-unit margin; their vertical centres are derived from the score digit height (`t*0.48+2` and `t*1.248+4` in its 480-unit space), at scales 0.96 and 0.576. Accuracy uses the score font and the skin's real `score-percent` glyph; foxy2920's percent is a wide bar, so the digits sit left of the bar exactly as in the editor. All of it is drawn in the gameplay skin pass; the song background is a separate full-screen UI layer, and the HUD introduces no FPS cap.

Conversion from other rulesets uses the larger `HitCirclePatternGenerator`/`SliderPatternGenerator` set and is not ported yet. Native-mania spinners use `SpinnerPatternGenerator` and are also explicitly deferred rather than approximated.

## Native client

A native `winit` + `wgpu` client now exists in `app/`. It loads native mania maps, converts them, generates autoplay frames, renders the falling mania scene, and feeds Auto or manual keyboard input through `ManiaPlayState`.

```powershell
cargo build -p oztapm-app --release
# Open the bundled start screen / song list.
.\target\release\oztapm.exe --resolution 1280x720 --scroll-speed 29
# Or jump straight into a specific .osu / .osz.
.\target\release\oztapm.exe --map path\to\file.osu --resolution 1280x720 --scroll-speed 29
.\target\release\oztapm.exe --map "path\to\pack.osz" --map-entry "Regular" --resolution 1280x720 --scroll-speed 29
```

With no `--map`, the client opens the **song library** instead of scanning the user's osu! songs. Five packs ship under `assets/maps`: `Dan ~ REFORM ~ FINAL` (4K ETA/ZETA), `4K LN Dan Courses v2 - Level 1` (4K 1st-4th Dan), `4K LN Dan Courses - EXTRA` (4K 17th Dan), `4K LN Dan Courses v2 ~ Stage 3 Map Pack ~` (4K, 17 difficulties), and `7K Dan Course - Dan Phase IV` (7K LN/Regular). More songs can be added at runtime by dragging `.osz` or `.osu` files onto the window. The start screen has Play, Mode / Speed, Settings, and Quit; Play opens the song/difficulty picker, which shows the selected difficulty's background and uses the skin's menu/pause art. The song list and difficulty list scroll around the current selection (five rows at a time), so imported maps remain reachable as the library grows. The picker uses compact side panels, leaving the center of the background visible; its **Map Details** corner shows OD, BPM, key count, length, object count, mapper, and difficulty name, and each difficulty row shows its OD. Songs preview automatically in the picker (crossfading between selections), and menu changes use a short black fade transition. Starting a song shows that background behind the falling-note playfield and waits at least four seconds with a **GET READY** countdown before notes and map audio begin. The bundled packs are extracted into `assets/maps`; the app never reads `%APPDATA%\osu` or the user's osu! song library.

Drag-and-drop support:

- `.osz` beatmap archives or standalone `.osu` files are imported immediately into the OZtapM data folder's `maps` directory and selected in the song picker. A standalone `.osu` also copies its referenced audio and background image.
- `.osk` skin archives show an **Add skin?** prompt with Add and Cancel. Add extracts the skin into the data folder's `skins` directory, switches to it immediately, and saves it as the active skin. Skins lacking menu/pause art fall back to the bundled foxy2920 menu/pause assets.
- Imported maps and the active imported skin are loaded on the next launch. Always `.osz`/`.osu`/`.osk`; the app never scans or modifies the user's osu! installation.
- The skin loader sniffs real image contents (some stable skins ship TIFF data in `.png` files), supports `name-0` stable frame fallbacks, and accepts PNG/JPEG menu backgrounds. Oversized skin menu/pause art is scaled into the UI atlas instead of being dropped.

The data folder is `%LOCALAPPDATA%\OZtapM` when writable. If Windows denies that location (sandboxed sessions, locked-down profiles, or portable setups), OZtapM falls back automatically to `oztapm-data` next to `oztapm.exe`, then the current directory, then `%TEMP%\OZtapM`; settings, imported songs, and imported skins all use the same resolved folder. The startup log prints the actual `data:` path.

The ordinary UI uses the bundled **DejaVu Sans** font (normal sans-serif text, not the old 5×7 pixel font) for the title, menus, song picker, settings, key binds, skin prompt, and pause-screen English labels. The font and its `LICENSE_DEJAVU` file are embedded from `app/assets/fonts`. The skin's own score/combo/accuracy/judgement glyphs remain untouched during gameplay.

The client still accepts an extracted `.osu` or an `.osz` archive directly; multi-difficulty archives can be filtered with `--map-entry TEXT` (matched against the `.osu` filename). The archive is extracted into a local cache and its `AudioFilename` is played through the default audio output with the gameplay clock. Extracted `.osu` files use their sibling audio file. Supported map audio formats are MP3, OGG/Vorbis, and FLAC; the built-in fallback demo has no audio file.

In gameplay, `Esc` pauses the game and shows the skin's pause overlay with full-row clickable **Resume**, **Retry**, and **Main Menu** controls; `Esc` again resumes. The pause menu stops map audio and freezes the map clock; resuming re-seeks audio to the frozen map time. A **Brightness** control sits in the bottom-right corner of the pause screen; it changes the gameplay background brightness in 5% steps and is persisted.

### Mode and speed

The default is **manual play at 1.00x** — the game no longer starts in Auto mode. Open **Mode / Speed** from the main menu, the song-select screen, or with `M`. The screen has explicit **Manual** and **Auto** buttons and a speed selector cycling `0.50x`, `0.75x` (HT / slow), `1.00x` (normal), `1.25x`, `1.50x` (DT / fast), and `2.00x`. The choice is saved and used by the next song. Auto remains available for watching or demonstration; manual uses the 4K/7K key binds. `Tab` still toggles Auto/Play live in gameplay and now also persists that choice, while `,` / `.` fine-tune the rate by 0.05x. The CLI equivalents are `--play` (the default), `--auto`, `--rate N`, `--dt`, and `--ht`.

### Settings

`Settings` on the main menu (or `S` from the main menu) opens the skin-styled settings screen:

- **Scroll speed**: adjust by 1.0 with the arrow buttons; the `[` / `]` gameplay hotkeys remain available.
- **Key binds**: remap the four 4K columns and seven 7K columns. Click a key button, press the replacement key, or click again/Esc to cancel. Duplicate and reserved navigation keys are rejected. Standard 5K/6K/8K defaults remain available for direct maps.
- **Resolution**: cycle `1280x720`, `1600x900`, `1920x1080`, `2560x1440`, and `3840x2160`; windowed resolutions resize immediately.
- **Frame cap**: cycle `Unlimited`, `60`, `120`, `144`, `240` (default), `360`, `480`, and `1000` FPS. `Unlimited` selects the unlocked immediate present mode.
- **Pacing**: cycle `Low latency`, `VSync`, and `Mailbox`. Low latency uses `Immediate` when capped and `Immediate`/unlocked when uncapped; VSync uses `Fifo`; Mailbox uses `Mailbox` with fallbacks. Selecting VSync or Mailbox from Unlimited starts from the 240 FPS cap so there is a budget to pace against.
- **Menu cap**: cycle `30`, `60` (default), `120`, and `Off`. Menus, song select, settings, mode/speed, pause, and results use this separate idle cap; `Off` falls back to the gameplay cap. Both caps being `Unlimited`/`Off` gives fully uncapped menus too.
- **Display**: toggle windowed / borderless fullscreen. `F11` still toggles at any time.

The capped pacer sleeps for most of the frame interval and spins for the final 0.5 ms, using a Windows high-resolution waitable timer rather than the coarse default sleep. The pacer starts each frame from its start time, so render time is inside the frame budget. The song clock and audio seek use their own wall-clock/decoder timing, and input events are judged with `Instant`-based map time, so changing any cap does not change scroll speed, hit windows, or judgement. `0` means uncapped; `fps_cap = 0` always forces an unlocked immediate present mode and normalises pacing to low latency.

Settings are saved to the OZtapM data folder's `settings.ini` (the same resolved folder used for imported maps and skins; see the fallback note above). Saved settings are used at startup; explicit command-line flags override them for that launch. This is OZtapM's own file and never reads/writes `%APPDATA%\osu`.

Frame-pacing CLI examples (config-file keys: `fps_cap`, `menu_fps_cap`, `pacing`):

```powershell
# Default: 240 FPS gameplay, 60 FPS menus, low-latency immediate present mode.
.\oztapm.exe

# Explicitly uncapped gameplay and menus, maximum FPS (Immediate).
.\oztapm.exe --fps-cap=unlimited --menu-fps-cap=0

# 240 FPS gameplay with VSync/FIFO, 60 FPS menus.
.\oztapm.exe --fps-cap=240 --pacing=vsync --menu-fps-cap=60

# Mailbox presentation with a 480 FPS cap.
.\oztapm.exe --fps-cap=480 --pacing=mailbox
```

Controls:

- `F1`: cycle resolution (`1280x720`, `1600x900`, `1920x1080`, `2560x1440`, `3840x2160`).
- `F11`: toggle borderless fullscreen.
- `[` / `]`: decrease/increase mania scroll speed.
- `,` / `.`: decrease/increase gameplay rate within 0.50x–2.00x.
- `Tab`: restart and toggle Auto / Play mode (also restarts after a failure); the selected mode is saved.
- `M`: open Mode / Speed from the main menu or song select.
- `D F J K`: 4K manual keys. Standard 5K–8K layouts are mapped as well.
- `S`: open Settings from the main menu.
- `Esc`: pause/resume during gameplay, back in song select/settings/key binds/mode, and quit from the main menu (or return to the main menu from results).
- In song select: Up/Down selects a song, Left/Right selects a difficulty, Enter plays, Esc goes back. Mouse clicks work on the same controls.
- In the pause menu: Esc resumes, R retries, M returns to the main menu, or click the corresponding skin button.

Renderer properties:

- Gameplay is one render pass; coloured quads and, when a skin is loaded, one textured vertex buffer using a single skin atlas texture. Menus, song select, settings, and mode/speed use a separate lazily built UI atlas; a paused game adds one foreground UI pass, and the playfield background is a separate full-screen UI layer. No MSAA, depth, post-processing, or particles.
- The surface requests per the selected pacing mode (`Immediate` for low-latency/uncapped when available, `Fifo` for VSync, `Mailbox` for mailbox) and the loop runs with `ControlFlow::Poll`. The default is 240 FPS gameplay / 60 FPS menus; the explicit uncapped mode (`--fps-cap=unlimited` or `--uncapped`, with `--menu-fps-cap=0` to uncap menus too) uses the unlocked immediate present mode.
- Capped mode uses the hybrid pacer: sleep most of the frame, then spin the final 0.5 ms. A Windows high-resolution waitable timer avoids coarse millisecond sleeps. Uncapped mode skips the pacer entirely.
- Low-power adapter preference and one in-flight frame are requested.
- The displayed window title reports live FPS, resolution, scroll speed, rate, fail mods, mode, HP, score/accuracy/combo, and map.
- Map audio is decoded with Symphonia and played through Rodio/CPAL. Playback is seeked to the current map time at start/restart, follows live rate changes, and stops when the results screen appears.
- Once a long note's head is hit, its hit position stays pinned to the judgement line and the body clips against that line while the tail approaches it, matching lazer's held-hold masking instead of letting the head continue through the line.

The client now judges manual and Auto play through the same mania state, hides judged notes, and shows live health, score/accuracy/combo, rate, and mods in the title; the playfield itself shows the skin's score, accuracy, combo, and hit judgements. 7K maps use the skin's 7K mania section (keys, notes, judgements, and HUD) and map audio plays in sync. The start screen, song picker, manual-by-default mode and speed selector (Manual/Auto, slow/HT/normal/fast/DT), per-song backgrounds, background-behind-playfield, pause overlay, settings screen (scroll speed, 4K/7K key binds, resolution, frame cap, pacing, menu cap, windowed/fullscreen), `.osz`/`.osu` map import, and `.osk` skin import are implemented. Background brightness, mouse/tablet sensitivity/flip/aspect, and remaining mod/ruleset parity are still pending.

## Verify

```powershell
cargo test --workspace --release
cargo run --release --example decode_beatmap -- path\to\file.osu
```

The current suite has 94 passing tests (78 engine tests and 16 client tests). Three supplied mania `.osu` files were
decoded and parsed with zero errors (15,988, 15,449, and 583 objects
respectively), and a synthetic standard map containing linear, Bezier, perfect
curve, Catmull, and spinner objects parsed with zero errors. Slider geometry
(linear, shortened linear, Bezier, perfect curve, and Catmull) was also compared
against the built C# OZtapM `osu.Game.dll` and matches its distance and midpoint
outputs. The same C# decoder was used to verify the synthetic map's slider
durations, repeat/node counts, Kiai, and sample volumes/banks; the Rust results
match.

Native mania conversion of the 15,988-object supplied map was also compared with
the C# `ManiaBeatmapConverter`: target/total columns, stage count, note/hold
counts, per-column object counts, and the first note's miss window all match.
The generated autoplay replay matches C# on that map as well: 16,944 frames with
identical timestamps and pressed-column lists for the compared frames.

A local smoke test of the native client reported about 3.1k–3.3k FPS on the
built-in demo and about 1.1k–1.45k FPS at 1366x768 on the 15,988-object map with
the foxy2920 skin, offscreen-object culling, and incremental health. The working
set was roughly 150 MB. FPS varies by machine. The default client caps
gameplay at 240 FPS and menus at 60 FPS; the explicit uncapped mode remains
available for maximum FPS.

Mania health was checked against the built C# `ManiaHealthProcessor` at HPDrainRate 5:

- One note miss: health `0.955`.
- Miss then Perfect: `0.9750679794303347` (validates the computed `HpMultiplierNormal`).
- Hold head/tail misses: `0.9775` / `0.9550000000000001`.
- Hold misses then a Perfect note: `0.9684787213749712` (validates hold nested max results in the multiplier simulation).

The fail mods were checked against the corresponding C# `ManiaHealthProcessor` conditions:

- No Fail at zero health, then a miss: health `0`, failed `false`.
- Sudden Death, then a miss: health `0.955`, failed `true`.
- Perfect, then a Great: health `1`, failed `true`.

Mania scoring was checked against the built C# `ManiaScoreProcessor`:

- Max score/combo for a two-note map: `1000000` / `2`.
- Perfect + Miss: total `181250`, accuracy `0.5`, combo `0`, highest combo `1`, rank `D`.
- All-Great: total `946049`, accuracy `0.9836065573770492`, rank `X`.
- A completed demo map reports `1000000 (100.00%) x27` in the live client title.

For skin geometry, a temporary copy of the C# OZtapM client was run at 1366x768
with Auto and the foxy2920 skin. Its visible key images are the full-column key
areas anchored to the playfield bottom; the round receptor centres coincide with
the frozen hold-head centres, and the long-note bodies display the actual
`LNB`/`LNB-red` PNG content. The Rust client was adjusted to match those
positions and images. The original C# OZtapM folder and profile were not
modified.

The headless judgement state was driven by the autoplay replay for all three
supplied maps. The 15,449-object and 583-object maps produced only Perfect
heads/tails/notes and IgnoreHit bodies. On the 15,988-object map one same-column
back-to-back hold boundary is continuously pressed in the C# replay frame
stream; the state mirrors that continuous input, so that boundary does not
produce a second press. The C# OZtapM project was not modified and mini-osu was
not used.

## foxy2920 skin notes

The client bundles `skins/foxy2920` and selects it by default (use `--skin PATH` to override).

- 4K legacy skin values are read from `skin.ini`: column widths/spacing, `HitPosition`, `JudgementLine`, and the per-column note/head/tail/body/key images. The foxy2920 4K hit position is `(480 - 460) * 1.6 = 32` units above the playfield bottom.
- The gameplay HUD additionally reads `ComboPosition`, `ScorePosition`, `ColourHold`, `[Fonts] ComboPrefix`/`ComboOverlap`, the `combo-0..9` glyphs, the 4K `Hit300g`/`Hit300`/`Hit200`/`Hit100`/`Hit50`/`Hit0` judgement images, and the `MainHUDComponents.json` score/accuracy scales. Values are converted from stable's 480-unit space with the same `* 1.6` constant used by the C# legacy skin decoder. The accuracy string uses the skin's `score-percent` glyph as-is, so foxy2920's 750x17 percent bar reproduces the editor's split between the in-stage accuracy digits and the top-right bar.
- Notes and hold heads/tails are bottom-anchored at their time position, matching lazer's `Anchor.BottomCentre` mania note pieces. Hold heads freeze at the hit line; bodies run between cap centres and sit under both caps.
- The visible legacy key image is the full-column key area anchored to the playfield bottom. Its height uses the texture's logical (`@2x`-aware) height, so the 150x375 receptor artwork becomes round. Notes sit on the same hit position; the receptor ring is drawn below the notes.
- The hold body uses the actual `LNB`/`LNB-red` PNG content (downscaled from 138x40000 to 138x1024 for the atlas), preserving the skin's cyan/red colour and alpha edges instead of drawing a flat sampled colour.
- The LNB top alpha fade is rendered using lazer's fixed 32,800-unit body-piece scale, so the long-note tail visibly fades just like the skin file. The body is split into a fade quad and a solid quad (or clipped to the fade slice for short holds). Offscreen holds/notes are culled before vertex generation.
- When a skin sets `JudgementLine: 0`, the client hides its own judgement line like lazer. The skin's receptor ring remains the visible hit target.

## Next layers

1. Finish results-screen animations and the remaining stable result actions (health graph trace, replay/watch and interactive buttons).
2. Lazer standard/taiko/catch rulesets and the remaining non-native conversion path.
3. Remaining mods beyond the implemented NF/SD/PF and rate adjustment (mod-specific mania gameplay and score/rank effects).
4. Gameplay background brightness, input/aspect settings, menus/song selection, and resolution persistence.
5. Full ruleset/input parity validation against the C# lazer reference.
