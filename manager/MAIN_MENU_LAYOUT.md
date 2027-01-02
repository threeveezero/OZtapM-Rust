# Pending main-menu placement update

Matches the supplied sketch's arrangement, preserving the background and existing
navigation. The latest correction restores original artwork on Play/Settings;
simpler supplied blue art is on dense secondary settings, key-bind, advanced and
music-popover controls instead:

- Logo in the upper-right, preserving its aspect ratio.
- Avatar/profile block in the upper-left, with the profile name beside the
  picture and a live local clock beneath the name (`LOCAL HH:MM:SS`, 24-hour).
  Clicking anywhere in the block opens the existing profiles screen.
- Play and Settings stacked in the lower-left.
- Smaller Exit button further down, aligned with those buttons.
- Existing GitHub/update icon remains anchored to the window's bottom-right.
- Mode/Speed and its readout are removed from the main menu. The existing Mode
  control remains in song select; library/help text stays below the profile.
- Play crossfades the menu wallpaper into the selected song wallpaper over 2.8s.
- Returning from song select uses the same 2.8s wallpaper fade.
- The retained menu soundtrack follows Menu Sounds volume, pauses silently before
  selected music plays, and fades back in from its saved position when selected
  music is paused/stopped. Its end crossfades into a loop starting at 1:00.

The latest song-select/artwork/audio refinements replace the earlier pending set: apply **all six** files
listed in `manager/SONG_SELECT_LAYOUT.md`, targeting matching files under
`app/src/`, together through
`OZtapM_Manager.bat`, then build when ready. Earlier scan-progress and skin fixes
are present in the current active source and are preserved in this pending copy.
No Apply, distributable build, release change, publication or upload was done.

The clock uses Windows' configured time zone/DST and is read as part of each menu
frame, so no profile writes, new worker, atlas rebuild or Cargo dependency is
needed. Non-Windows builds show an unavailable-time placeholder rather than
incorrectly labeling UTC as local time. The large profile/clock block remains
main-menu-only. Song select now has its own compact chip above the right-hand
panel, leaving room for the music triangle.

Original menu-only verification: **76 application tests passed**, including a complete-menu layout
test with account and update controls at 640x480, 1024x768, 1280x720, 1366x768,
1920x1080 and 2560x1080. It checks placement, non-overlapping clickable bounds,
logo aspect ratio and logo/control separation. Clock formatting, updated clock
glyphs, profile-block bounds and unchanged song-select chip placement are also
covered. The combined six-file update now passes **86 application tests** and
**84 manager backend tests**; the latest artwork follow-up passes **93 application tests**.
Those counts describe earlier revisions. See the song-select notes for the current
six filenames, follow-up verification, coverage and limits.
Live GUI inspection is not done.

Original source inventory and `ui.rs` baseline:
`manager/change-baselines/main-menu-layout-20270102-031230/`.
The previous pending layout and this follow-up's active-source inventory:
`manager/change-baselines/main-menu-profile-clock-20270102-031650/`.
Latest follow-up baseline: `manager/change-baselines/song-select-refinements-20270102-044342/`.
Artwork follow-up baseline: `manager/change-baselines/button-art-20270102-045907/`.
Current follow-up baseline: `manager/change-baselines/menu-polish-audio-20270102-053755/`.
