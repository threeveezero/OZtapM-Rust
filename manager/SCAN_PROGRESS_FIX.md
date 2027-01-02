# Pending scan-progress / indexing fix

The previous external-library update is now active in `app/src`. This follow-up
is pending only. It is now combined with the skin-import compatibility follow-up:
apply **all six** files in `updates/` together, then build through
the manager when ready. Destinations are the matching filenames under `app/src/`:

- `library_source.rs`: two-stage enumeration/indexing, real progress, partial
  library snapshots, skipped counts, resilient worker failure reporting.
- `library.rs`: bounded metadata-only external indexing; defer full gameplay
  decoding and star calculation instead of doing it for every external chart.
- `main.rs`: integrate partial results, update progress without repeated UI-atlas
  work, and fill/cache an external chart's star rating from its first loaded play.
- `ui.rs`: progress/activity bar, real counts/elapsed time/current filename,
  direct Song Select, disable restarting an active scan, readable Windows paths.
- `content_safety.rs` and `skin_store.rs`: skin compatibility fix and regression
  tests; see `manager/SKIN_IMPORT_FIX.md`. `main.rs` also refreshes imported skins.

## What to expect

1. **Finding charts** shows folders and `.osu` files discovered, plus elapsed time.
   Its moving bar is activity, not an invented percentage while the total is unknown.
2. **Indexing** shows checked/total charts and percentage, mania maps found, current
   filename, non-mania/invalid/inaccessible-or-linked counts, and elapsed time.
3. The first mania result is published immediately after indexing it; further
   snapshots are published at most once per second and a final result at completion.
   Click **Song Select** to browse discovered maps without waiting for all charts.
   Results are not merged during gameplay/results or a pending start/transition.
4. Completion points to Song Select. Zero matches, unavailable folders, limits and
   worker failures have explicit states instead of an indefinite scanning message.
   Already listed maps survive a worker failure; Rescan can retry afterwards.
5. Choose Folder/Disconnect/Back remain usable during scanning. Rescan is disabled
   while busy, so repeated clicks cannot continuously cancel/restart the scan.

**No maps are transferred.** Charts, music and backgrounds stay in osu!'s folder;
only OZtapM's in-memory library references them. This preserves the requested
zero-duplicate-song-storage behavior. Local duplicate charts still take precedence.

External charts initially show **SR --**, not a misleading zero-star rating. Their
rating is filled when that chart is first loaded for play and retained across
library merges in the current run. Indexing no longer decodes/converts every chart
just to calculate a rating. Existing bounded chart/path checks remain in place.

The `\\?\` prefix in the screenshot is Windows' normal extended-path form, not
proof of an invalid folder. The new UI hides it for display only; the actual path
is unchanged so long-path support is retained.

## Verification / scope

`manager/tests/verify-pending-game.ps1` now overlays only currently pending Rust
files into an isolated source fixture, rather than requiring all eight files from
the already-applied previous update. It compiles/runs tests offline without Apply,
running the game, packaging a release, or reading the real osu! Songs folder.

Coverage includes real-worker completion, progress without library replacement,
real totals/skipped counts, partial publication before completion, active Rescan
deduplication, zero-result/failure handling, retained partial maps, stale events,
read-only files, junction rejection, replay reconnection and UI controls.
Combined verification result: **74 application tests and 84 manager backend tests passed**.
All active `app/src` file hashes still match the saved pre-change inventory.

This is a code-level bottleneck fix, not a measured benchmark or diagnosis of the
user's actual Songs contents. Disk/network I/O may still take time; elapsed time
continues advancing and the most recently reported filename remains visible.
No persistent index cache or external file changes are introduced.

Active source baselines: `manager/change-baselines/scan-progress-20270102-022356/`.
No active source, existing game executable or release ZIP was changed by this fix.
