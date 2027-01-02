# Pending song-select and menu update

## Review / Apply together

All game changes remain staged in `updates/`. Through `OZtapM_Manager.bat`,
review and Apply **all six files together**, then build only when ready:

| Pending file | Manager destination |
| --- | --- |
| `updates/main.rs` | `app/src/main.rs` |
| `updates/ui.rs` | `app/src/ui.rs` |
| `updates/song_select.rs` | `app/src/song_select.rs` |
| `updates/song_select_ui.rs` | `app/src/song_select_ui.rs` |
| `updates/audio.rs` | `app/src/audio.rs` |
| `updates/menu_music.rs` | `app/src/menu_music.rs` (new retained theme player) |

This follow-up is based on the current active sources, which already include the
previous redesign, renderer crossfade support and embedded button artwork.
Do not apply just `main.rs`/`ui.rs`: these six files depend on each other.
Avatar/name and live local clock remain.
The main-menu Mode/Speed button and readout are removed; Mode remains in song select.
The latest correction restores original artwork on main-menu Play/Settings and
song-select Play/Mode. Simpler supplied blue art is on dense settings, key-bind,
advanced and music-panel controls instead. Song cards are unchanged and image-free.
The purple/white triangle remains standalone, without artwork behind it.
No Cargo/dependency changes are required. No Apply, distributable build, game
launch, release modification, publication or upload was performed.

## Song select

- Two columns: four visible playable-difficulty cards on the left; saved plays
  stacked vertically on the right. Every difficulty remains selectable.
- Cards show title, artist, beatmapper and difficulty/key count, with plain panel
  geometry and text/stars only: no covers, placeholder images or skin illustration.
  Hover expansion and retraction both animate over 200 ms. Switching cards or
  reversing mid-animation continues from the current width; leaving the song
  zone or window retracts smoothly. Rebuilding the same rows preserves animation.
- Adjacent blue star silhouettes fill continuously across each fractional star,
  including 0.25, 0.50 and 0.79. Unrated external cards temporarily show `SR --`.
- Bottom search matches title, artist, mapper, difficulty and key count. Click
  to type; Backspace edits; Enter/Escape releases focus without starting play.
  Arrow keys select cards after search loses focus. Wheel over the left column
  scrolls cards; wheel over the plays panel scrolls saved plays.
- 4K/7K buttons filter native library difficulties. Click the active filter again
  to return to all key counts. The gap after 7K is intentionally empty.
- The circle switches plays <-> chart preview. Preview initially starts near the
  chart middle, using bundled Foxy sprites and the actual gameplay field renderer,
  configured scroll speed (including 29), rate adjustment and upscroll setting.
  Notes/holds/receptor lighting derive from current audio time, without scoring
  state. No score, accuracy, combo, judgement HUD, saved plays or replay writing.
  Transport seeks survive detail loading and preview toggling. There is no fixed
  15-second loop: manually sought charts restart from zero only at chart/audio end;
  otherwise the automatic preview restarts near the middle. Paused seeks stay paused.
  The preview fits inside its panel and shrinks below the open transport controls.
- Supplied blue artwork is nine-sliced on dense secondary controls, preserving its
  rounded corners instead of stretching the entire image or reusing it everywhere.
- OD, HP, chart duration and numeric star rating sit beneath the panel.
- Bottom-right **Mode** opens the existing rate/play-mode screen; Play and Back
  remain accessible. The compact account chip sits above the right panel.
- The standalone purple triangle with white outline (no circular backing) opens
  pause/resume, -5s/+5s, a seek bar and song-volume
  controls. It reuses the existing song player, not an additional audio stream.
  Volume controls use the existing shared song/music setting, not a new per-map
  persisted volume. Unsupported seeking reports an error instead of faking sync.
- Music/effects/brightness steps are now 1%; pause volume and brightness sliders
  expose every percent from 0 through 100. Rate stepping is unchanged.
- Menu controls fade out and the gameplay skin fades in over a separate retained
  background. Results/failure screens keep their existing fade behavior.
- Main-menu Play -> song select crossfades the old/new wallpapers over 2.8 seconds
  with smooth easing, retaining the outgoing texture underneath rather than fading
  through black. Only wallpaper is retained, not outgoing menu controls.
- Song select -> main menu uses that same 2.8-second fade and preserves outgoing
  song-background brightness instead of clearing the retained wallpaper.
- Foxy chart-preview visibility uses a reversible 0.35-second fade; records fade
  in the opposite direction. Its existing configured-scroll rendering is preserved.

## Transport and retained menu theme

- Pressing the seek bar captures a scrub and pauses selected audio before pointer
  movement. The chart follows the pointer without audio seeks during motion;
  release commits one seek and restores the user's pause choice. Cursor exit,
  focus loss and navigation finish safely. Dragging a different control across
  the bar cannot start a scrub.
- The theme has a separate retained player, never the selected song's player.
  It plays before the first selection and as fallback when selected music is
  paused/stopped; scrubbing and gameplay cannot activate the fallback.
- Selected music pauses/resumes immediately, without intentional fade delay.
  Starting/resuming it first silences and pauses the theme. Pausing selected
  music fades the theme in over 0.65 seconds from its retained decoder position,
  not zero. No ducked overlap between theme and selected music.
- **MENU SOUNDS + THEME** controls clicks and the theme independently of music
  volume. Only the existing local bundled soundtrack is used; no new music is
  generated, downloaded, or embedded.
- At its end, the theme crossfades over 1.2 seconds to a streaming decoder
  positioned at **1:00**. Only files too short for that position fall back to zero.
  This build's Vorbis decoder cannot seek: one worker prepares the next loop
  ahead of time by discarding its first minute. The compressed source is shared,
  bounded to 16 MiB / 20 minutes, and validated as single-stream Vorbis Ogg.
  The bundled track is ten minutes long. No full-track PCM allocation is needed.
  Worker failures are reported without retry storms.
- Existing unsupported chart-audio seek errors remain visible; gameplay/replay
  clock and source-time semantics are unchanged.

## Responsiveness and safety

The external scanner remains metadata-only, opt-in, read-only and native-mania-only.
One detail worker decodes/rates the selected chart, then only the four visible
cards, one at a time. The request slot and result slot each hold at most one
item; generation tokens discard stale work after rapid selection changes. The
main thread retains only the selected detailed chart. Cached numeric ratings
survive library merges, as before. There is no bulk background star-rating pass.

No card covers are decoded or uploaded. Scrolling reuses the existing font/skin
atlas, retaining one bounded 2048x2048 RGBA CPU atlas (16 MiB). Selected-background
changes still use the existing UI asset rebuild path. During wallpaper crossfade,
one outgoing GPU UI texture/bind group is temporarily retained and then released.
The selected detail retains its converted beatmap for the Foxy preview; frame
rendering binary-searches the relevant time range, including crossing long holds.
Foxy is loaded only when preview is enabled and the key count changes (or gameplay
has replaced its shared GPU atlas), not on each frame or for the whole library.

`button_art.rs` embeds the original supplied PNG's 14,359 bytes verbatim (SHA-256
`13d774ce4d02cc6d377f3a6a45d8dca5727347694f7f6946b10a96f8f37f3bea`).
Only transparent canvas padding is cropped when the UI atlas builds; visible
pixels are retained and resampled to 286x126 in a reserved, non-overlapping slot.
No runtime absolute Pictures path, added dependency, skin replacement or original
image modification is needed. All game changes remain Rust-file updates.

Chart identity is checked against indexed content before preview conversion.
Existing bounded local reads, safe image/audio validation, asset containment,
replay identity/storage compatibility and skin import protections remain in use.

## Verification / outstanding live checks

- Isolated offline overlay verifier: **102 application tests passed, 0 failed**.
  Run: `powershell -NoProfile -ExecutionPolicy Bypass -File manager/tests/verify-pending-game.ps1`.
- Manager backend: **84 tests passed** via
  `python -B -m unittest discover -s manager/tests -p test_oztap_manager.py`.
- Tests cover reversible hover animation, text-only cards, standalone triangle,
  seek retention and actual-end looping, non-overlapping scaled targets at six
  resolutions (640x480 through 2560x1080), reserved button space, search/filter
  navigation, empty results, preview metadata/identity, long holds, worker stale
  results, Foxy preview geometry/clipping/scroll speed/upscroll/HUD exclusion,
  deterministic backward seeking, smooth wallpaper interpolation, foreground-only opacity,
  every 1% slider target, and existing menu/clock/scanner/skin/replay regressions.
  Additional artwork tests check byte identity, transparency/cropping, atlas
  separation and secondary-control-only placement (not primary buttons/cards).
- Read-only `Project.destination` checks confirm the six destinations above.
- All **26** active `app/src/` files match the fresh pre-change SHA-256
  inventory. The verifier's uniquely created disposable source was removed;
  the older pre-existing residual fixture directory was left alone.
- **Not live-tested:** exact sketch appearance in the running game, real audio
  seeking/rate sync/device behavior, animated transitions, or a real external
  osu! Songs library. Review these after choosing to Apply and build, especially
  Foxy preview sizing, live hover reversal and paused/backward/forward seeks at
  both normal and modified rates. CPU geometry tests do not validate a live GPU.
- Latest regression coverage also checks scrub capture/commit and preserved pause
  choice, reversible preview fades, both wallpaper directions, theme exclusion,
  time-based fades, independent volume buses, actual bundled Ogg duration and
  streaming loop preparation at 1:00, plus malformed Ogg metadata rejection.
  The ten-minute loop seam and actual device pause/resume remain live checks.

Latest application test log:
`C:\Users\Mohamed\AppData\Local\Temp\opencode\menu-polish-tests.log` (UTF-16).

Fresh baseline preserving the six active files and full active-source inventory:
`manager/change-baselines/song-select-refinements-20270102-044342/`.
The verifier allowlist now also includes `scene.rs` and `renderer.rs`; its isolated
overlay workflow and forward-timestamp protection remain unchanged.
Latest artwork follow-up baseline (previous pending UI files, docs, verifier,
unmodified supplied PNG and active-source/image hash inventories):
`manager/change-baselines/button-art-20270102-045907/`.
The verifier also allows the new `button_art.rs` embedded resource.

Current follow-up baseline (five active sources, docs, verifier and full active-source inventory):
`manager/change-baselines/menu-polish-audio-20270102-053755/`.
The verifier additionally allows `menu_music.rs`; timestamp protection is unchanged.
