"""Windows Tk/native-drop smoke check. All application writes use a fixture."""
import ctypes
from ctypes import wintypes
from pathlib import Path
import queue
import sys
import tempfile
import zipfile
from unittest.mock import patch

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from oztap_manager import Manager
from oztap_manager_core import SourceChange, SourcePreview, VersionReport


def main():
    with tempfile.TemporaryDirectory(prefix=".gui-", dir=Path(__file__).parent) as folder:
        root = Path(folder)
        (root / "app/src").mkdir(parents=True)
        (root / "Cargo.toml").write_text('[workspace]\nmembers=["app"]')
        (root / "app/Cargo.toml").write_text('[package]\nname="oztapm-app"\nversion="0.1.0"\n')
        (root / "app/src/main.rs").write_text("old main\n")
        (root / "release").mkdir()
        with zipfile.ZipFile(root / "release/OZtapM-win64_v1.0.3_test.zip", "w") as content:
            content.writestr("OZtapM/.oztapm-version", "v1.0.3")
        dropfile = root / "drop/main.rs"
        dropfile.parent.mkdir()
        dropfile.write_text("new main\n")
        app = Manager()
        try:
            app.set_project(root)
            app.update()
            assert len(app.tabs.tabs()) == 4
            assert "0.1.0" in app.local_source.get()
            assert "v1.0.3" in app.local_zip.get()
            assert "Unknown" in app.local_portable.get()
            assert app.version.get() == "v1.0.4", "Next tag must not pretend to be the current version"
            assert "Nothing to apply" in app.next_step.get()
            assert str(app.apply_button["state"]) == "disabled"
            with patch("oztap_manager.filedialog.askopenfilenames", return_value=()) as dialog:
                app.add_files()
                assert dialog.call_args.kwargs["filetypes"] == [("Rust source files", "*.rs")]
            with patch.object(app, "run") as run:
                app.import_paths([root / "notes.txt"])
                assert not run.called, "Non-Rust drops must not be imported"
            # Opening / refresh reads pending Rust only and does not stage tools.
            (root / "updates").mkdir()
            inbox = root / "updates/main.rs"
            inbox.write_text("new main\n")
            (root / "updates/ignored.py").write_text("not a Rust update")
            app.refresh_project_status()
            assert [item.relative for item in app.pending] == ["app/src/main.rs"]
            assert "review the 1 Rust" in app.next_step.get()
            assert str(app.apply_button["state"]) == "normal"
            assert app.pending[0].source.is_relative_to(root / ".oztapm-manager")
            app.pending[0].selected = False
            app.load_updates()
            assert not app.pending[0].selected, "Reading the inbox must preserve an explicit deselection"
            app.clear()
            assert "still in updates/" in app.next_step.get()
            assert app.drop and app.drop.previous, "Native Windows drop hook missing"

            class DROPFILES(ctypes.Structure):
                _fields_ = [("offset", wintypes.DWORD), ("point", wintypes.POINT),
                            ("nonclient", wintypes.BOOL), ("wide", wintypes.BOOL)]

            # Same HDROP payload format Explorer sends. The window callback
            # owns/frees it via DragFinish after SendMessageW.
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel.GlobalAlloc.argtypes = [wintypes.UINT, ctypes.c_size_t]
            kernel.GlobalAlloc.restype = wintypes.HGLOBAL
            kernel.GlobalLock.argtypes = [wintypes.HGLOBAL]
            kernel.GlobalLock.restype = ctypes.c_void_p
            kernel.GlobalUnlock.argtypes = [wintypes.HGLOBAL]
            data = (str(dropfile) + "\0\0").encode("utf-16-le")
            header = DROPFILES(ctypes.sizeof(DROPFILES), wintypes.POINT(0, 0), False, True)
            handle = kernel.GlobalAlloc(0x42, len(data) + ctypes.sizeof(header))
            assert handle
            pointer = kernel.GlobalLock(handle)
            assert pointer
            ctypes.memmove(pointer, ctypes.byref(header), ctypes.sizeof(header))
            ctypes.memmove(pointer + ctypes.sizeof(header), data, len(data))
            kernel.GlobalUnlock(handle)
            app.drop.user.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
            app.drop.user.SendMessageW.restype = ctypes.c_ssize_t
            app.drop.user.SendMessageW(app.drop.hwnd, 0x233, handle, 0)
            dropped = None
            while True:
                try:
                    kind, value = app.events.get_nowait()
                except queue.Empty:
                    break
                if kind == "drop":
                    dropped = value
            assert dropped == [dropfile], f"Wrong native drop paths: {dropped}"
            app.pending = app.project.ingest(dropped)
            app.redraw()
            app.tree.selection_set("0")
            app.show_diff()
            assert "old main" in app.diff.get("1.0", "end")
            assert "new main" in app.diff.get("1.0", "end")

            with patch("oztap_manager.messagebox.askyesno", return_value=True), \
                    patch("oztap_manager.messagebox.showinfo"), \
                    patch("oztap_manager.messagebox.showerror") as errors:
                app.apply()  # Fixture project ONLY.
                timeout = [False]

                def check():
                    if not app.busy:
                        app.quit()
                    else:
                        app.after(40, check)

                def expired():
                    timeout[0] = True
                    app.quit()

                app.after(40, check)
                timer = app.after(10000, expired)
                app.mainloop()
                app.after_cancel(timer)
                assert not timeout[0], "GUI apply timed out"
                assert not errors.called, f"GUI operation failed: {errors.call_args}"
            assert (root / "app/src/main.rs").read_text() == "new main\n"
            assert app.last_backup
            assert not inbox.exists(), "Applied matching inbox copies should be archived"
            assert not app.pending
            assert "Nothing to apply" in app.next_step.get()
            assert str(app.apply_button["state"]) == "disabled"
            app.project.restore(app.last_backup)
            assert (root / "app/src/main.rs").read_text() == "old main\n"
            # Exercise GUI publication wiring without any GitHub calls.
            x86 = root / "OZtapM-win32_fixture.zip"
            x64 = root / "OZtapM-win64_fixture.zip"
            app.version.set("v0.1.1")
            # Build button wiring must select the game target, not Python's bitness.
            for architecture, output in (("win32", x86), ("win64", x64)):
                with patch("oztap_manager.messagebox.askyesno", return_value=True) as confirmation, \
                        patch("oztap_manager.build_release", return_value=output) as build, \
                        patch.object(app, "run") as run:
                    app.build(architecture)
                    assert ("32-bit" if architecture == "win32" else "64-bit") in confirmation.call_args.args[1]
                    result = run.call_args.args[1]()
                    run.call_args.args[2](result)
                    assert build.call_args.kwargs == {"architecture": architecture}
                    assert app.archive.get() == str(output)
            with patch("oztap_manager.messagebox.askyesno", return_value=False), \
                    patch.object(app, "run") as run:
                app.build("win32")
                assert not run.called, "Cancel must not start the 32-bit build"
            for archive in (x86, x64):
                with zipfile.ZipFile(archive, "w") as content:
                    content.writestr("OZtapM/oztapm.exe", b"MZfixture")
                    content.writestr("OZtapM/assets/chart.osu", "chart")
                    content.writestr("OZtapM/skins/default/skin.ini", "skin")
            app.version.set("v0.1.1")
            app.archive.set(str(x86))
            for attach, second in ((False, str(x64)), (True, "")):
                app.extra_archive.set(second)
                app.attach_release.set(attach)
                with patch("oztap_manager.messagebox.askyesno", return_value=True) as confirmation, \
                        patch("oztap_manager.publish_release", return_value="fixture-url") as publish, \
                        patch.object(app, "run") as run, \
                        patch("oztap_manager.messagebox.showerror") as errors:
                    app.publish()
                    assert confirmation.called
                    assert not errors.called, errors.call_args
                    assert run.called
                    run.call_args.args[1]()  # Call captured worker with mocked publication.
                    assert publish.call_args.kwargs["attach"] == attach
                    assert publish.call_args.args[4] == ([x86] if attach else [x86, x64])
            # Source preview/selection/commit confirmation uses API mocks only.
            change = SourceChange("app/src/main.rs", 9, "digest", "blob", "100644", "Modified")
            preview = SourcePreview("threeveezero/OZtapM-Rust", "main", "old-head", "old-tree", (change,), ())
            with patch("oztap_manager.preview_source", return_value=preview), \
                    patch.object(app, "run") as run:
                app.preview_source_changes()
                result = run.call_args.args[1]()
                run.call_args.args[2](result)
                assert app.source_tree.get_children() == ("0",)
                assert not app.source_selected
                app.select_sources(True)
                assert app.source_selected == {0}
            with patch("oztap_manager.messagebox.askyesno", return_value=True) as confirmation, \
                    patch("oztap_manager.publish_source", return_value="fixture-commit-url") as publish, \
                    patch.object(app, "run") as run:
                app.upload_source()
                assert confirmation.called
                assert "main" in confirmation.call_args.args[1]
                assert "app/src/main.rs" in confirmation.call_args.args[1]
                run.call_args.args[1]()
                assert publish.call_args.args[1] == preview
                assert publish.call_args.args[2] == [change]
            with patch("oztap_manager.messagebox.askyesno", return_value=False), \
                    patch.object(app, "run") as run:
                app.upload_source()
                assert not run.called, "Cancel must not start source upload"
            app.open_source_tab()
            assert app.tabs.index(app.tabs.select()) == 2
            app.open_versions_tab()
            assert app.tabs.index(app.tabs.select()) == 3
            report = VersionReport("threeveezero/OZtapM-Rust", "main", "fixture-time", "0.1.0", "0.2.0", "v0.2.0",
                                   "v0.1.1", "v0.2.1", 1, (), "Local: 0.1.0\nGitHub: v0.2.0\nReview local updates before upload.")
            with patch("oztap_manager.check_versions", return_value=report) as check_versions, \
                    patch.object(app, "run") as run:
                app.compare_versions()
                result = run.call_args.args[1]()
                run.call_args.args[2](result)
                assert check_versions.called
                assert app.version_report == report
                assert "GitHub: v0.2.0" in app.version_output.get("1.0", "end")
            with patch("oztap_manager.messagebox.askyesno", return_value=False):
                app.use_suggested_version()
                assert app.version.get() == "v0.1.1", "Cancel must not change planned version"
            app.review_checked_source()
            assert app.source_repo.get() == report.repo
            assert app.source_branch.get() == "main"
            assert app.tabs.index(app.tabs.select()) == 2
            with patch("oztap_manager.messagebox.askyesno", return_value=True):
                app.use_suggested_version()
                assert app.version.get() == "v0.2.1"
                assert app.version_report is None, "Changing inputs must invalidate cached advice"
            assert 'version="0.1.0"' in (root / "app/Cargo.toml").read_text(), "Version choice must not rewrite Cargo files"
            print("PASS: GUI startup, native WM_DROPFILES, diff preview, threaded Apply and backup restoration.")
            print("PASS: local source/ZIP distinction, next tag, Rust-only chooser/drop, auto inbox review and archive after Apply.")
            print("PASS: GUI dual-architecture upload and attach-existing confirmation/worker wiring (mocked).")
            print("PASS: 32/64-bit build confirmation, target selection, ZIP selection and cancellation (mocked).")
            print("PASS: source preview, explicit selection, publication confirmation and cancel (mocked).")
            print("PASS: version comparison, source-upload shortcut, suggested tag confirm/cancel, stale-report invalidation (mocked).")
            print("No active project files changed; no real build or upload.")
        finally:
            app.close()


if __name__ == "__main__":
    main()
