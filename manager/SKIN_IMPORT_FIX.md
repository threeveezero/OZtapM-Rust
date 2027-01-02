# Pending fix: legitimate skins rejected by content validation

## Confirmed reproduction

A new round-trip regression test packed **all 498 files of the existing bundled
foxy2920 skin** into an `.osk`, imported it through the actual safety-layer path,
then loaded the extracted skin for 4K and 7K.

Before the audio compatibility change this failed at:

```text
validate content Skin\count1s.wav
Caused by: media signature mismatch
```

The file is ordinary MPEG/MP3 audio named `.wav`, a legacy osu! skin convention.
`count3s.wav` has the same mismatch. `drum-sliderwhistle.wav` is an empty sound
placeholder. These are not script detections: the validator's file-extension
expectations were incompatible with the skin. A whole import was silently
rejected when even one such file failed validation.

## Changes

- Recognize supported audio signatures (WAV/MP3/Ogg/FLAC) independently of which
  allowed audio extension is used. Executables/random non-audio bytes still fail.
- Skip empty skin-audio placeholders instead of rejecting the whole skin.
- Read legacy Windows-1252 and BOM-marked UTF-16 INI/text files using the existing
  size/control-character/line limits. Charts and JSON remain strict UTF-8.
- Do not extract unused skin readmes/editor metadata/other-client configuration.
  Only images, audio, `skin.ini` and the consumed `MainHUDComponents.json` are
  eligible. A bad unused file therefore cannot block the usable skin assets.
- Accept conventional leading `./` archive roots while keeping rejection of
  `..`, absolute/drive/device/ADS paths, aliases, links and unsafe layouts.
- Refresh UI assets after applying a background skin import, so an accepted skin
  is visible without an unrelated screen change.
- Add file context to validation errors for direct diagnostic tests. Background
  rejection remains silent as previously requested: no new notifications/logs.

All archive sizes/ratios/entry limits, individual image bounds and the aggregate
pixel limit are unchanged. Required/consumed malformed assets still reject the
import. Scripts/executables are not extracted or executed. The original `.osk`
is never modified, including on rejection. This is local input validation, not
antivirus or proof that arbitrary files are harmless.

## Apply together with scan progress

There are now **six pending Rust files**, all targeting `app/src/<same name>`:
`main.rs`, `library.rs`, `library_source.rs`, `ui.rs`, `content_safety.rs`,
`skin_store.rs`. Review and Apply all six through the manager, then build when
ready. No active source, distributable, existing release ZIP or user skin archive
was changed here. Test compilation used a disposable source fixture only.

The full bundled-skin archive now imports and loads successfully for 4K and 7K.
Tests also cover wrong-extension audio, empty sounds, legacy encodings, ignored
extras, disguised executables, malformed consumed JSON, binary INI, traversal,
cleanup and original-file preservation.

Combined result: **74 application tests and 84 manager backend tests passed**.
The disposable-fixture verifier also forces the test crate to rebuild on each
run, preventing Cargo from reusing an executable with a deleted fixture path
embedded in `CARGO_MANIFEST_DIR`.

No rejected user `.osk` was present inside the project, so the user's exact skin
has not been verified. If a particular skin still fails after applying/building,
provide its filename/path for a narrow read-only diagnosis; do not disable the
entire safety layer to work around it. A live GUI import/audition remains untested.
