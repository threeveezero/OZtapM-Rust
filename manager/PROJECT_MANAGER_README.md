# OZtapM Project Manager

**Launch `OZtapM_Manager.bat` from the project root**, next to `Cargo.toml`.
The Python application and its tests/docs live in `manager/`, NOT `updates/`.
Keep that folder in place. No pip installation is required.

## Start here

1. Read **Your project right now** at the top. It separates:
   - **Source declaration:** `app/Cargo.toml`, not necessarily your game version.
   - **Latest local game ZIP:** version read inside the newest ZIP per architecture,
     not guessed from filenames. A ZIP is not proof of an installed/running version.
   - **Installed / portable game:** version-marker files, or **Unknown** if absent.
   - **Build evidence:** future manager builds record their source fingerprint;
     after editing/applying source, the status tells you to rebuild. Older ZIPs
     without a build record cannot be claimed to match current source.
2. **Pending Rust changes** loads `updates/` automatically. If it says
   **Nothing to apply**, there is no source update to apply. Do not select tools
   or old update archives to fill the list.
3. When there are changes, review their destinations/diffs and **Apply selected
   Rust changes**. Applying source does NOT rebuild the game.
4. In **Build & publish**, choose 32-bit or 64-bit. **NEXT build / release tag**
   is a plan for the new ZIP, not a claim about the current game. Its initial
   suggestion is the next patch above known local versions; check GitHub before
   publishing, and edit it if appropriate.
5. Publishing is optional, separate, and always needs confirmation.

### Folder meanings

| Folder | Purpose |
| --- | --- |
| `updates/` | Inbox: ONLY pending Rust `.rs` files. Normally empty. |
| `manager/` | Manager tools, tests and instructions. Never apply this folder. |
| `.oztapm-manager/` | Private import snapshots and source/build records. |
| `backups/manager-*/` | Before-apply backups for Restore. |
| `backups/update-history/` | Applied inbox copies and preserved older update history. |
| `release/` | Built game ZIPs; existing ZIPs/player data are kept. |

No previous files were deleted in the reorganization. Older docs in
`manager/legacy-docs/` are historical; use this README for current locations.

## Requirements

- Windows and Python **3.11+** with Tcl/Tk (standard python.org installer).
- No pip packages. Native Windows Explorer drag-and-drop is built in.
- For builds: Rust/rustup, the MSVC toolchain, and Visual Studio C++ Build Tools
  with a Windows SDK. Same tools as the previous release BAT.
- For publishing: GitHub CLI (`gh`), repository write access, and a one-time
  `gh auth login` in a terminal. Your existing CLI login is reused; this app
  never asks for or stores a token.

Run normally, **not as administrator**: Windows blocks Explorer file drops
into elevated apps. **Add Rust files** also works without drag-and-drop.

## 1. Check, review and apply AI updates

1. Put needed `.rs` files in `updates/` and click **Refresh status** / **Read
   updates/**, or use **Add Rust files** (the chooser only shows `.rs`). Rust
   file/folder drops work too; other file types are ignored for Apply.
2. Only **New / Modified** files appear. Byte-identical copies are hidden;
   **Archive already applied** offers to move those out of the inbox after
   confirmation, without changing active source.
3. Review destinations and diffs. Uncheck anything you do not want to apply.
4. Click **Apply selected Rust changes** and confirm. The button is disabled
   when no changes are selected. Applied matching inbox files are archived into
   `backups/update-history/`. Unselected/newly edited inbox files stay pending.

Flat Rust files follow the existing updater's routing: known engine files,
`lib.rs` and `mania_*.rs` go to `src`; other Rust files go to `app/src`.
`build.rs` goes to `app/build.rs`. Ambiguous destinations are rejected rather
than guessed. The Apply interface accepts Rust files only, not Python/BAT,
instructions, assets, Cargo manifests or ZIPs.

For nested Rust files, keep their project structure, for example:

```text
app/src/main.rs
app/src/updater.rs
src/mania_play.rs
```

Source/destination paths outside supported project folders, traversal,
linked paths, duplicate targets and oversized imports are rejected.
Import limits: 64 MB/file, 512 MB total, 5000 files. Folder imports skip hidden
folders, build output and historical `applied_*` update folders.

Imports are snapshotted under `.oztapm-manager/incoming`. Importing/comparing
does not modify originals or active source. After successful Apply, only
byte-matching copies inside `updates/` are archived; external originals are
never moved. Inbox changes reload at startup; external selections are session-only.

### Backups and undo

- Before applying, only overwritten files are copied to
  `backups/manager-<timestamp>/files`, with a `manifest.json` transaction log.
- Files changed on disk after comparison block Apply. Click **Recheck** and
  review the new comparison before trying again.
- A failed apply attempts to restore old files automatically.
- **Restore a backup** lets you undo a successful apply. Choose the folder
  containing `manifest.json`. It also removes files that update newly added.
- Restore refuses to overwrite newer edits. Keep the backup and resolve
  those conflicts manually instead of discarding your work.
- Backup folders and import snapshots are retained, not auto-pruned.
  Once no longer needed, you can remove old ones manually while the app is closed.

Avoid editing the same files or running another updater while Apply/Restore
is in progress. Close a game running from Cargo's output folder before building.

Apply, Build and Publish are separate operations. A failed **build** does
not automatically undo your source changes; use Restore if desired. Undo
restores source/assets only, not Cargo artifacts, ZIPs or GitHub releases.

## 2. Build the Windows EXE

On **Build & publish**, enter a numeric version such as **`v0.1.1`**, then choose
**Build 64-bit EXE + ZIP** or **Build 32-bit EXE + ZIP**. These build the Rust
game, not a different Python application. This builds the current **on-disk** source; apply
your selected imports first if you want them included.

The architecture-aware icon fix is already installed in this project.
For another project with the old icon builder, x86 preflight explains the
required `app/build.rs` fix rather than silently applying source changes.

The app makes a small source-only backup, runs the selected Windows Cargo release
build with static CRT, and writes architecture-specific outputs:

```text
target/x86_64-pc-windows-msvc/release/oztapm.exe
release/OZtapM-win64_v0.1.1_<timestamp>.zip

target/i686-pc-windows-msvc/release/oztapm.exe
release/OZtapM-win32_v0.1.1_<timestamp>.zip
```

The ZIP contains `OZtapM/oztapm.exe`, bundled assets and skins, a README, and
`.oztapm-version` matching the version field. Cargo.toml/Cargo.lock versions
are **not rewritten**. The build checks the EXE's PE machine field before
packaging to avoid mislabeling an x64 executable as x86 (or vice versa).
The current in-game updater selects x64 assets only; **update x86 manually**.

Requires Visual Studio C++ Build Tools with MSVC x86/x64 tools and Windows SDK.
The manager installs the selected Rust target through rustup if missing.
The Python interpreter's own bitness does not select the game architecture.

Existing release ZIPs and portable player data are kept. Only explicit game
files are packaged; `OZtap DATA`/profiles are not included. Music and images
already compressed are stored without recompression to speed packaging.
Source backups are **not full backups of your media/library**.
The manager builds directly to a versioned ZIP; it does not replace either
BAT-built portable folder. Building selects the new ZIP in the primary upload
field. To publish both architectures, build each using the same version, then
browse to the earlier ZIP in **Other architecture (optional)**. Building alone
never uploads or publishes anything.

The first build can still take time or need internet for Rust components and
dependencies. Only build trusted code: Cargo can execute `build.rs` scripts.
Operations run in the background with live logs. Wait for completion before
closing; there is no unsafe force-cancel button.

## 3. Name and publish a GitHub release

1. Default repository: **`threeveezero/OZtapM-Rust`** (already made public).
2. Optionally **Check GitHub access** to see your account/permissions.
3. Choose a new numeric version and optional display title.
4. Build, or **Choose existing ZIP**: either `OZtapM-win32_*.zip` or
   `OZtapM-win64_*.zip`. To upload both, choose the second ZIP using
   **Other architecture (optional)**. At most one ZIP per architecture.
   A ZIP's existing version marker must match the version field. BAT-built
   ZIPs without a marker get a version-stamped copy under `release` before
   upload; originals remain untouched, and media isn't recompressed.
5. **Publish release**, check the repository/version/ZIP, then confirm.

For a new release, the app creates a **draft**, uploads the selected ZIP(s),
then publishes. A release including x64 is marked latest. An x86-only release
is explicitly **not** marked latest, so it doesn't displace the x64 update.
The existing in-game updater still selects win64 assets; update x86 manually.

To add your 32-bit build to an existing 64-bit release (or vice versa), enter
the **same version tag**, choose the missing architecture's ZIP, and check
**Add to existing release** before Publish. This uploads only: it does not
change title, notes, draft/public status, or latest status. It refuses an
architecture that already has an asset. Existing assets are never overwritten
or deleted, and `--clobber` is never used.

If uploading/publishing fails, a draft or partial upload may remain: inspect
the link/error before retrying. This version does not resume partial uploads.
Release titles apply only to new releases. Check architecture by your build
process: renaming a ZIP doesn't convert its executable to 32/64-bit.

You can build either architecture directly in the manager, or choose ZIPs from
the optional legacy BAT builders under `manager/`. Prefer the Python interface.

The **Build & publish** tab uploads only ZIPs—**it does not publish source**.
GitHub may create the version tag on the remote default branch, so keep
remote source in sync using the separate source tab before creating a release
if you want the remote tag's source archives to match your build.
Publishing to a public repository makes the ZIP downloadable by everyone.

## 4. Update your repository's source code

Open **Advanced: upload source**.
This works even if your project folder has no
`.git` directory. It uses your existing GitHub CLI login and the GitHub Git
Database API; no local Git initialization, staging, commit, or push is run.

1. Enter the repository (default `threeveezero/OZtapM-Rust`).
2. Enter an **existing branch**, or leave it blank to use the remote default.
3. Click **Preview source changes**. This contacts GitHub **read-only** and
   compares current on-disk files with that branch. Apply any AI imports first.
4. Review the New/Modified paths and sizes. **Nothing is selected by default**;
   check files individually or use Select all/none. Unchanged files are omitted.
5. Enter a commit message, then **Publish selected source**. The confirmation
   shows the repository, branch and selected files. Cancel sends nothing.

After confirmation the manager snapshots the selected files into
`backups/source-publish-*/files`, uploads blobs, creates **one commit** based
on the previewed commit, and updates the chosen branch without force. It
preserves remote-only files: **no deletions, wholesale tree replacement or
history reset**. It preserves existing executable file modes. It refuses a
local file that changed after preview, or a remote branch that advanced.
Refresh the preview and review again instead of overwriting someone else's work.

Protected branches still enforce GitHub's rules. If the branch refuses direct
updates, use an existing branch that permits commits and open a pull request
in GitHub yourself. This feature does not create branches/PRs or merge changes.

**Scope:** active `src`, `app/src`, embedded `app/assets`, `examples`, `tests`,
Cargo/build files and supported root helpers/documents. It excludes game song
packs/skins, EXEs/archives, builds, historical backups, `updates`, player data,
hidden files (except `.gitignore` / `.cargo/config.toml`), and linked paths.
The `manager/` tools and `.oztapm-manager/` state are outside this game-source
publication scope; do not try to apply them as Rust updates.
Supported files are at most **8 MB each**, at most **500 changes / 50 MB** per
preview. Excluded files are listed in Activity and trigger a warning.

**Public repo warning:** selected files become public. Review code, asset
licensing and credentials yourself. The app checks for some common token and
private-key patterns, but secret detection is **best-effort, not a guarantee**.
It does not scan previous remote history for exposed credentials.

Uploads and the final branch update use GitHub's normal permissions. No
force-update is used. A failed operation may leave unreferenced blobs/commits;
the branch is updated only at the final step. A network failure at that final
step can leave success uncertain: inspect the branch/commit URL and
`backups/source-publish-*/publish.json` before retrying. A successful source
publication is not undone by the local **Restore a backup** feature; use
GitHub/Git revert if needed. This does not create tags or game releases.

## 5. Compare your local version with GitHub

Open **Advanced: GitHub versions**, then **Check local vs GitHub**.
Enter your repository, an existing branch
(blank uses its default), and the planned release tag. This check is read-only
and uses your existing GitHub CLI login; write permission is not required.

The report shows:
- Your local `app/Cargo.toml` version and the branch's version, including
  inherited workspace versions.
- The highest numeric published stable release, compared numerically rather
  than alphabetically. Drafts/prereleases aren't treated as stable, but their
  tags still count as reserved. All tag/release pages are checked.
- Eligible new/different local source paths, and selected ZIP version markers.
- Recommendations to review local updates, review/upload source, or choose a
  fresh release tag. Missing manifests and incomplete comparisons are flagged.

**Use suggested tag…** asks before changing only the manager's planned tag.
It never edits `Cargo.toml`, changes an existing ZIP, builds, or publishes.
Rebuild a ZIP if its embedded version no longer matches your chosen tag.
**Review / upload source…** opens source upload for the checked repository and
branch; preview and explicit file selection are still required before upload.

Matching versions do not prove matching code; differing source files do not
prove which side is newer without shared history. Remote-only paths, staged
`updates`, media packs and local EXEs aren't compared. Manager builds embed
the chosen tag without rewriting Cargo's package version, so Cargo can be stale.
Reports are timestamped snapshots. Changing settings or completing an
apply/restore/publication invalidates the advice; recheck after external edits
or new GitHub activity. Network errors are not reported as “up to date.”

## Verification

```powershell
py -3 -B -m unittest discover -s manager/tests -p test_oztap_manager.py -v
py -3 -B manager/tests/smoke_manager_gui.py
```

Offline fixtures cover import/routing, diff inputs, changed-file protection,
apply/restore, injected-failure rollback, ZIP safety, source-only backup,
mocked Windows build/packaging and mocked GitHub publication/error handling.
The GUI smoke check exercises the real native file-drop message, diff preview,
threaded Apply and restoration against a disposable fixture project.
84 backend tests pass, including Rust-only import, inbox archival/preservation,
empty-inbox behavior, honest local version/build evidence, x86/x64 target selection, target installation,
separate output preservation, icon-fix preflight, PE machine validation,
failed-build protection, numeric version comparisons, paginated tags,
draft/prerelease handling, workspace versions, read-only permissions, ZIP marker
warnings, source preview/selected commit, stale-file
and branch-change checks, protected-branch handling, credential exclusions,
remote-link rejection, x86-only and dual-architecture upload,
adding the other architecture to an existing release, version stamping,
duplicate-architecture rejection and no-clobber protection.
The GUI smoke check also covers source-preview/selection/confirmation/cancel,
version reports, suggested-tag confirmation/cancel, stale-report handling,
the Rust-only chooser/drop, auto-inbox review, version labels and inbox cleanup,
and both build buttons' confirmation/target/ZIP-selection/cancel wiring
with mocked GitHub calls. No live Cargo build or GitHub publication was
performed during development.
