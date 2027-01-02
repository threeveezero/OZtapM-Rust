# Pending: external osu! Songs and menu-back sound

## Apply when ready

These changes are **pending**, not installed in the existing v1.0.3 game/ZIP.
In `OZtapM_Manager.bat`, review and Apply **all eight** Rust files from `updates/`
together, then use your normal build workflow when you want a new game ZIP.
No manifest version, release tag or existing release artifact was changed here.
The manager's normal Apply backup/history behavior is unchanged.

| Pending file | Destination | Purpose |
| --- | --- | --- |
| `main.rs` | `app/src/main.rs` | Settings, navigation, source integration, loaded-chart ID |
| `library.rs` | `app/src/library.rs` | Metadata IDs and merged local/external library |
| `library_source.rs` | `app/src/library_source.rs` | New opt-in read-only background scanner |
| `profiles.rs` | `app/src/profiles.rs` | Stable chart IDs, unique play IDs, legacy compatibility |
| `storage.rs` | `app/src/storage.rs` | Profiles/replays beside the game, not in osu! |
| `audio.rs` | `app/src/audio.rs` | Back-sound effect using the existing volume controls |
| `ui.rs` | `app/src/ui.rs` | Beatmap-library controls |
| `menu_back.rs` | `app/src/menu_back.rs` | New embedded, unmodified user-provided WAV |

The sound is embedded as Rust bytes so the update inbox needs only `.rs` files.
There is no runtime dependency on the original WAV path and no new Cargo dependency.
Original active source copies were preserved under
`manager/change-baselines/external-songs-20270102-013851/`.

## Using the feature after applying and building

1. Open **Settings → Beatmap library → Choose folder**.
2. Select osu!stable's `Songs` folder, or its install folder containing `Songs`.
3. Let the background scan finish, then use the normal song-select screen.
4. Click **Rescan** after downloading/deleting maps in osu!.
5. **Disconnect** removes that source from the displayed library; it never deletes
   songs, scores or replays. The selected source is remembered across restarts.

Only native mania charts (`[General] Mode: 3`) are added from this source, not
standard/taiko/catch conversions. osu!lazer's managed storage is not supported as
a loose Songs folder; exported ordinary beatmap folders work.

Charts, audio and backgrounds stay in their original locations. There is no
map/media cache or import copy. Bundled songs and intentional drag/drop imports
continue to work as before, and local copies take precedence over identical
external charts. No osu! account, network scan or website request is used.

The scanner is cancellable, has one worker and one latest pending request/result,
and skips linked/junction directories and invalid chart files. It has a 500,000
entry / 50,000 accepted-chart / four-level traversal budget. A limited scan says
so. An offline folder can be reconnected with Rescan when it becomes available.
Results wait until outside gameplay/results and screen/start transitions before
replacing the displayed library. Existing bounded path/media checks also apply
when loading externally referenced assets; this is not antivirus certification.

## Replay identity and storage

- A chart ID is SHA-256 of its contents with BOM/line-ending normalization, not
  its filename, installation path or website beatmap number.
- Moving/renaming or re-downloading **the same chart contents** reconnects its
  records and replays. Different content, including metadata edits, gets a
  different ID; a changed chart is not silently treated as the old revision.
- The ID is captured from the text actually loaded for play. A song disappearing
  while playing does not stop its record/replay from being saved.
- Each new play has its own random 128-bit ID; equal scores within the same
  second cannot overwrite each other. Replay files are created without overwrite.
- Existing record formats and legacy replay filenames/owner identifiers remain
  readable. Exact old chart-byte IDs are checked as aliases without rewriting
  old records or encrypted replay data.

New replay layout, relative to `oztapm.exe`:

```text
OZtap DATA/Profiles/
  secret.bin
  profile-01/
    records.dat
    replays/sha256-<chart-content-id>/<unique-play-id>.rep
```

Back up **the entire `OZtap DATA/Profiles` folder, including `secret.bin`**. The map
ID cannot recover replay files if those files or their local key are lost.
If the game folder is not writable, replay persistence is unavailable rather
than silently saving somewhere else; the library settings screen warns about
this. Move the game to a writable location and restart. Any pre-existing saves
in an older fallback location are left untouched, not automatically moved or merged.

Back/Escape menu navigation (including song select, settings, mode/key-bind/profile
screens, results/failure, and leaving the pause menu) uses the supplied
`SCPH-10000_00024.wav`. Forward selection/hover sounds are unchanged. The WAV is
embedded verbatim (34,682 bytes, 1.867 seconds), SHA-256:
`0457838de53a1027569871234c9b0e5b521a37106a4c741ccb103af6e9f8941e`.

## Verification

From the project root:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File manager/tests/verify-pending-game.ps1
```

This overlays the eight files into a unique disposable source copy, compiles/runs
the test executable offline, then removes only that fixture. It never applies the
changes, runs the real game or packages a release. `-CheckOnly` checks compilation
without running tests. Result: **64 application tests passed**, covering the old
safety suite plus mixed-mode filtering, external-file snapshots, junctions,
cancellation/stale results, duplicate hiding, replay reconnection after deletion,
legacy/new serialization, equal-score replay separation, portable storage, scaled
UI targets, back-sound routing and the supplied WAV's checksum/decoding.

Not performed: a live GUI/gameplay audition, a scan of the user's real osu!
library, or a new distributable build. After building, manually check selecting
your actual Songs folder, playback, replay watching after re-downloading the same
chart, restart persistence, and the audible Back/Escape sound at your chosen volume.
