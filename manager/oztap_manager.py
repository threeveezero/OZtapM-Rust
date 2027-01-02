"""Review/apply AI updates, build OZtapM, and publish GitHub releases.

Run with Python 3.11+ on Windows. No pip packages are required.
"""
from __future__ import annotations

import ctypes
import difflib
import os
from pathlib import Path
import queue
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, simpledialog, ttk
from tkinter.scrolledtext import ScrolledText
import webbrowser

from oztap_manager_core import (
    BUILD_TARGETS, DEFAULT_REPO, TEXT_EXTENSIONS, ManagerError, PendingFile, Project,
    build_release, github_status, publish_release, repository, safe_target,
    sha256, upload_architecture, validate_release, version_tag,
    preview_source, publish_source,
    check_versions,
    local_overview,
)


class WindowsDrop:
    """Native Explorer file drops, without tkinterdnd2 or pip dependencies."""

    def __init__(self, window: tk.Tk, events: queue.Queue):
        self.hwnd = self.previous = None
        self.callback = None
        if os.name != "nt":
            raise ManagerError("Native file drops are available on Windows. Use Add files/folder here.")
        from ctypes import wintypes
        self.user = ctypes.WinDLL("user32", use_last_error=True)
        self.shell = ctypes.WinDLL("shell32", use_last_error=True)
        result_type = ctypes.c_ssize_t
        self.proc_type = ctypes.WINFUNCTYPE(result_type, wintypes.HWND, wintypes.UINT,
                                            ctypes.c_size_t, ctypes.c_ssize_t)
        self.setter = getattr(self.user, "SetWindowLongPtrW", self.user.SetWindowLongW)
        self.setter.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_void_p]
        self.setter.restype = ctypes.c_void_p
        self.user.CallWindowProcW.argtypes = [ctypes.c_void_p, wintypes.HWND, wintypes.UINT,
                                               ctypes.c_size_t, ctypes.c_ssize_t]
        self.user.CallWindowProcW.restype = result_type
        self.user.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
        self.user.GetAncestor.restype = wintypes.HWND
        self.shell.DragAcceptFiles.argtypes = [wintypes.HWND, wintypes.BOOL]
        self.shell.DragQueryFileW.argtypes = [wintypes.HANDLE, wintypes.UINT, wintypes.LPWSTR, wintypes.UINT]
        self.shell.DragQueryFileW.restype = wintypes.UINT
        self.shell.DragFinish.argtypes = [wintypes.HANDLE]
        window.update_idletasks()
        self.hwnd = self.user.GetAncestor(window.winfo_id(), 2)  # GA_ROOT: Tk wrapper HWND

        def on_message(hwnd, message, wparam, lparam):
            if message == 0x0233:  # WM_DROPFILES
                try:
                    count = self.shell.DragQueryFileW(wparam, 0xFFFFFFFF, None, 0)
                    paths = []
                    for index in range(count):
                        length = self.shell.DragQueryFileW(wparam, index, None, 0)
                        buffer = ctypes.create_unicode_buffer(length + 1)
                        self.shell.DragQueryFileW(wparam, index, buffer, length + 1)
                        paths.append(Path(buffer.value))
                    events.put(("drop", paths))
                except Exception as error:
                    events.put(("log", f"File drop failed: {error}"))
                finally:
                    self.shell.DragFinish(wparam)
                return 0
            return self.user.CallWindowProcW(self.previous, hwnd, message, wparam, lparam)

        self.callback = self.proc_type(on_message)
        ctypes.set_last_error(0)
        self.previous = self.setter(self.hwnd, -4, ctypes.cast(self.callback, ctypes.c_void_p))
        if not self.previous:
            raise ctypes.WinError(ctypes.get_last_error())
        self.shell.DragAcceptFiles(self.hwnd, True)

    def close(self):
        if self.hwnd and self.previous:
            self.shell.DragAcceptFiles(self.hwnd, False)
            self.setter(self.hwnd, -4, self.previous)
            self.previous = None


class Manager(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("OZtapM Project Manager")
        self.geometry("1190x950")
        self.minsize(1000, 800)
        self.events = queue.Queue()
        self.busy = False
        self.pending: list[PendingFile] = []
        self.project = None
        self.last_backup: Path | None = None
        self.controls = []
        self.project_text = tk.StringVar()
        self.status = tk.StringVar(value="Ready. Drop update files anywhere in this window.")
        self.version = tk.StringVar(value="")
        self.local_source = tk.StringVar(value="Source version: choose a project")
        self.local_zip = tk.StringVar(value="Latest local ZIP: unknown")
        self.local_portable = tk.StringVar(value="Installed game: unknown")
        self.local_build = tk.StringVar(value="Build status: not checked")
        self.next_step = tk.StringVar(value="Choose your project to see pending Rust changes.")
        self.inbox_same = 0
        self.inbox_changed = 0
        self.release_title = tk.StringVar(value="")
        self.repo = tk.StringVar(value=DEFAULT_REPO)
        self.archive = tk.StringVar()
        self.extra_archive = tk.StringVar()
        self.attach_release = tk.BooleanVar(value=False)
        self.source_repo = tk.StringVar(value=DEFAULT_REPO)
        self.source_branch = tk.StringVar(value="")
        self.commit_message = tk.StringVar(value="Update OZtapM source")
        self.source_preview = None
        self.source_selected = set()
        self.version_branch = tk.StringVar(value="")
        self.version_report = None
        self.version_context = None
        self.version_summary = tk.StringVar(value="Check versions before deciding whether to update or publish.")
        self._layout()
        for variable in (self.repo, self.version_branch, self.version, self.archive, self.extra_archive):
            variable.trace_add("write", self.invalidate_version_check)
        self.protocol("WM_DELETE_WINDOW", self.close)
        candidate = Path(__file__).resolve().parent
        for folder in (candidate, candidate.parent):
            if (folder / "app/src/main.rs").is_file():
                self.set_project(folder)
                break
        self.drop = None
        try:
            self.drop = WindowsDrop(self, self.events)
        except Exception as error:
            self.log(f"Native drag-and-drop unavailable: {error}. Add files/folder still works.")
        self.after(80, self.poll)

    def button(self, parent, text, command, **pack):
        button = ttk.Button(parent, text=text, command=command)
        button.pack(**pack)
        self.controls.append(button)
        return button

    def _layout(self):
        style = ttk.Style(self)
        style.theme_use("clam")
        style.configure("Title.TLabel", font=("Segoe UI", 19, "bold"))
        style.configure("TButton", padding=(10, 6))
        style.configure("Treeview", rowheight=26)
        body = ttk.Frame(self, padding=16)
        body.pack(fill="both", expand=True)
        ttk.Label(body, text="OZtapM  /  Project Manager", style="Title.TLabel").pack(anchor="w")
        ttk.Label(body, text="1. Apply pending Rust changes   →   2. Build the game   →   3. Publish only when ready").pack(anchor="w", pady=(4, 8))
        project_bar = ttk.Frame(body)
        project_bar.pack(fill="x", pady=(0, 10))
        ttk.Label(project_bar, text="Project: ").pack(side="left")
        ttk.Entry(project_bar, textvariable=self.project_text, state="readonly").pack(side="left", fill="x", expand=True, padx=6)
        self.button(project_bar, "Choose project…", self.choose_project, side="left")
        self.button(project_bar, "Refresh status", self.refresh_project_status, side="left", padx=(6, 0))

        overview = ttk.LabelFrame(body, text="Your project right now — local facts, not the next release tag", padding=8)
        overview.pack(fill="x", pady=(0, 8))
        for variable in (self.local_source, self.local_zip, self.local_portable, self.local_build):
            ttk.Label(overview, textvariable=variable, wraplength=1100).pack(anchor="w")
        ttk.Label(overview, textvariable=self.next_step, wraplength=1100, font=("Segoe UI", 10, "bold")).pack(anchor="w", pady=(5, 0))

        self.tabs = ttk.Notebook(body)
        self.tabs.pack(fill="both", expand=True)
        updates = ttk.Frame(self.tabs, padding=10)
        release = ttk.Frame(self.tabs, padding=16)
        self.tabs.add(updates, text="  1. Pending Rust changes  ")
        self.tabs.add(release, text="  2. Build & publish  ")
        source = ttk.Frame(self.tabs, padding=12)
        self.tabs.add(source, text="  Advanced: upload source  ")
        versions = ttk.Frame(self.tabs, padding=12)
        self.tabs.add(versions, text="  Advanced: GitHub versions  ")
        ttk.Label(updates, text="Only Rust (.rs) changes belong in updates/. New/changed files are selected below; identical files are hidden. Nothing applies automatically.", wraplength=1080).pack(anchor="w")
        actions = ttk.Frame(updates)
        actions.pack(fill="x", pady=8)
        for text, command in (("Add Rust files…", self.add_files), ("Read updates/", self.load_updates),
                              ("Recheck", self.recheck), ("Archive already applied", self.archive_identical),
                              ("Edit destination…", self.edit_destination), ("Clear list", self.clear)):
            self.button(actions, text, command, side="left", padx=(0, 5))
        panes = ttk.Panedwindow(updates, orient="vertical")
        panes.pack(fill="both", expand=True)
        tree_frame = ttk.Frame(panes)
        self.tree = ttk.Treeview(tree_frame, columns=("include", "status", "path", "size", "origin"), show="headings", selectmode="extended", height=8)
        for column, title, width in (("include", "Apply", 50), ("status", "State", 85), ("path", "Project destination", 300),
                                      ("size", "Bytes", 75), ("origin", "Imported from", 330)):
            self.tree.heading(column, text=title)
            self.tree.column(column, width=width, minwidth=45, stretch=column in {"path", "origin"})
        scroll = ttk.Scrollbar(tree_frame, orient="vertical", command=self.tree.yview)
        self.tree.configure(yscrollcommand=scroll.set)
        scroll.pack(side="right", fill="y")
        self.tree.pack(side="left", fill="both", expand=True)
        self.tree.bind("<<TreeviewSelect>>", lambda _: self.show_diff())
        self.tree.bind("<Button-1>", self.toggle)
        self.tree.bind("<space>", self.toggle_selected)
        panes.add(tree_frame, weight=2)
        preview = ttk.LabelFrame(panes, text="Comparison — current project vs imported update", padding=5)
        self.diff = ScrolledText(preview, height=6, wrap="none", font=("Consolas", 10), state="disabled")
        self.diff.pack(fill="both", expand=True)
        self.diff.tag_configure("add", foreground="#157a35")
        self.diff.tag_configure("remove", foreground="#bf2e2e")
        panes.add(preview, weight=3)
        apply_bar = ttk.Frame(updates)
        apply_bar.pack(fill="x", pady=(8, 0))
        self.apply_button = self.button(apply_bar, "Apply selected Rust changes…", self.apply, side="left")
        self.button(apply_bar, "Restore a backup…", self.restore, side="left", padx=8)
        ttk.Label(apply_bar, text="Applied inbox files move to backups/update-history/; updates/ stays clean.").pack(side="left", padx=4)

        release.columnconfigure(1, weight=1)
        fields = (("GitHub repository", self.repo), ("NEXT build / release tag (editable)", self.version),
                  ("Release title (optional)", self.release_title), ("Windows release ZIP", self.archive))
        for row, (label, variable) in enumerate(fields):
            ttk.Label(release, text=label).grid(row=row, column=0, sticky="w", padx=(0, 16), pady=7)
            entry = ttk.Entry(release, textvariable=variable)
            if variable is self.archive:
                entry.configure(state="readonly")
            else:
                self.controls.append(entry)
            entry.grid(row=row, column=1, sticky="ew", pady=7)
        choose_zip = ttk.Button(release, text="Choose existing ZIP…", command=self.choose_archive)
        choose_zip.grid(row=3, column=2, padx=(8, 0))
        self.controls.append(choose_zip)
        ttk.Label(release, text="Other architecture (optional)").grid(row=4, column=0, sticky="w", padx=(0, 16), pady=7)
        ttk.Entry(release, textvariable=self.extra_archive, state="readonly").grid(row=4, column=1, sticky="ew", pady=7)
        other = ttk.Frame(release)
        other.grid(row=4, column=2, padx=(8, 0))
        self.button(other, "Choose ZIP…", lambda: self.choose_archive(extra=True), side="left")
        self.button(other, "Clear", lambda: self.extra_archive.set(""), side="left", padx=(5, 0))
        attach = ttk.Checkbutton(release, text="Add to existing release (upload only; do not republish or change title/latest)", variable=self.attach_release)
        attach.grid(row=5, column=0, columnspan=3, sticky="w", pady=7)
        self.controls.append(attach)
        hint = ("The tag above is for your NEXT build, not your current version. Suggested from local files; check GitHub before publishing.\n"
                "Build embeds the chosen tag; it does not rewrite the Cargo source version shown above.\n"
                "Build 64-bit or Build 32-bit below. Separate Cargo targets and ZIPs keep both builds.\n"
                "BAT ZIPs without a version marker get a stamped copy; originals are kept. x86 updates are manual.\n"
                "GitHub sign-in: run `gh auth login` in a terminal once. No token is stored by this app.")
        ttk.Label(release, text=hint, justify="left", wraplength=820).grid(row=6, column=0, columnspan=3, sticky="w", pady=14)
        buttons = ttk.Frame(release)
        buttons.grid(row=7, column=0, columnspan=3, sticky="w", pady=10)
        self.button(buttons, "Check GitHub access", self.check_github, side="left")
        self.button(buttons, "Build 64-bit EXE + ZIP…", self.build, side="left", padx=8)
        self.button(buttons, "Build 32-bit EXE + ZIP…", lambda: self.build("win32"), side="left", padx=(0, 8))
        self.button(buttons, "Publish release…", self.publish, side="left")
        ttk.Label(release, text="Previously built ZIPs and portable player data are kept. Build / upload run in the background.").grid(row=8, column=0, columnspan=3, sticky="w", pady=12)

        ttk.Label(source, text="Upload selected CURRENT project source files as one GitHub commit. No local Git checkout required.", wraplength=900).pack(anchor="w")
        source_fields = ttk.Frame(source)
        source_fields.pack(fill="x", pady=8)
        source_fields.columnconfigure(1, weight=1)
        for row, (label, variable) in enumerate((("Repository", self.source_repo),
                                                ("Branch (blank = default)", self.source_branch),
                                                ("Commit message", self.commit_message))):
            ttk.Label(source_fields, text=label).grid(row=row, column=0, sticky="w", padx=(0, 12), pady=4)
            entry = ttk.Entry(source_fields, textvariable=variable)
            entry.grid(row=row, column=1, sticky="ew", pady=4)
            self.controls.append(entry)
        source_actions = ttk.Frame(source)
        source_actions.pack(fill="x", pady=6)
        self.button(source_actions, "Preview source changes", self.preview_source_changes, side="left")
        self.button(source_actions, "Select all", lambda: self.select_sources(True), side="left", padx=6)
        self.button(source_actions, "Select none", lambda: self.select_sources(False), side="left")
        self.button(source_actions, "Publish selected source…", self.upload_source, side="right")
        source_table = ttk.Frame(source)
        source_table.pack(fill="both", expand=True)
        self.source_tree = ttk.Treeview(source_table, columns=("include", "status", "path", "size"), show="headings", selectmode="extended", height=9)
        for column, label, width in (("include", "Upload", 65), ("status", "State", 90), ("path", "Project source path", 590), ("size", "Bytes", 100)):
            self.source_tree.heading(column, text=label)
            self.source_tree.column(column, width=width, stretch=column == "path")
        source_scroll = ttk.Scrollbar(source_table, orient="vertical", command=self.source_tree.yview)
        self.source_tree.configure(yscrollcommand=source_scroll.set)
        source_scroll.pack(side="right", fill="y")
        self.source_tree.pack(side="left", fill="both", expand=True)
        self.source_tree.bind("<Button-1>", self.toggle_source)
        self.source_tree.bind("<space>", self.toggle_source_rows)
        self.source_summary = tk.StringVar(value="Preview first; no files are selected automatically.")
        ttk.Label(source, textvariable=self.source_summary, wraplength=950).pack(anchor="w", pady=6)
        ttk.Label(source, text="Source only: src, app/src, embedded app/assets, examples, tests and root build/helpers.\n"
                  "Excludes song packs/skins, builds, updates, backups and player data. Remote-only files are preserved.\n"
                  "Review for secrets before selecting. Apply imported updates first; this sends on-disk files only.\n"
                  "On a public repository, selected source becomes public. No force pushes or automatic remote deletion.",
                  wraplength=950, justify="left").pack(anchor="w", pady=4)

        ttk.Label(versions, text="Read-only comparison: decide whether to review local updates, upload source, or choose a new release version.", wraplength=950).pack(anchor="w")
        version_fields = ttk.Frame(versions)
        version_fields.pack(fill="x", pady=8)
        version_fields.columnconfigure(1, weight=1)
        for row, (label, variable) in enumerate((("GitHub repository", self.repo),
                                                ("Branch (blank = default)", self.version_branch),
                                                ("Planned build/release tag", self.version))):
            ttk.Label(version_fields, text=label).grid(row=row, column=0, sticky="w", padx=(0, 12), pady=4)
            entry = ttk.Entry(version_fields, textvariable=variable)
            entry.grid(row=row, column=1, sticky="ew", pady=4)
            self.controls.append(entry)
        version_actions = ttk.Frame(versions)
        version_actions.pack(fill="x", pady=6)
        self.button(version_actions, "Check local vs GitHub", self.compare_versions, side="left")
        self.button(version_actions, "Use suggested tag…", self.use_suggested_version, side="left", padx=6)
        self.button(version_actions, "Review / upload source…", self.review_checked_source, side="left")
        self.version_output = ScrolledText(versions, height=13, wrap="word", font=("Consolas", 10), state="disabled")
        self.version_output.pack(fill="both", expand=True, pady=6)
        ttk.Label(versions, textvariable=self.version_summary, wraplength=950).pack(anchor="w")
        ttk.Label(versions, text="Nothing is downloaded, applied or uploaded by a version check. Tags alone cannot prove code is newer.\n"
                  "The suggested tag only fills the Build & publish field after confirmation; it never rewrites Cargo.toml or an existing ZIP.",
                  wraplength=950, justify="left").pack(anchor="w", pady=6)

        log_frame = ttk.LabelFrame(body, text="Activity", padding=5)
        log_frame.pack(fill="x", pady=(10, 4))
        self.output = ScrolledText(log_frame, height=4, state="disabled", font=("Consolas", 9), wrap="word")
        self.output.pack(fill="both", expand=True)
        self.progress = ttk.Progressbar(body, mode="indeterminate")
        self.progress.pack(fill="x", pady=(3, 4))
        ttk.Label(body, textvariable=self.status).pack(anchor="w")

    def log(self, value):
        self.output.configure(state="normal")
        self.output.insert("end", str(value) + "\n")
        self.output.see("end")
        self.output.configure(state="disabled")

    def worker_log(self, value):
        self.events.put(("log", str(value)))

    def error(self, error):
        self.log(f"ERROR: {error}")
        messagebox.showerror("OZtapM Project Manager", str(error), parent=self)

    def run(self, label, work, done=None):
        if self.busy:
            return
        self.busy = True
        self.status.set(label)
        for widget in self.controls:
            widget.configure(state="disabled")
        self.progress.start(12)

        def task():
            try:
                self.events.put(("done", (done, work(), None)))
            except Exception as error:
                self.events.put(("done", (done, None, error)))
        threading.Thread(target=task, daemon=True).start()

    def poll(self):
        for _ in range(200):
            try:
                kind, value = self.events.get_nowait()
            except queue.Empty:
                break
            if kind == "log":
                self.log(value)
            elif kind == "drop":
                if self.busy:
                    self.log("Busy; drop the update files again when the current operation finishes.")
                else:
                    self.import_paths(value)
            elif kind == "done":
                self.busy = False
                self.progress.stop()
                for widget in self.controls:
                    widget.configure(state="normal")
                callback, result, error = value
                self.status.set("Failed — see activity log." if error else "Ready.")
                if error:
                    self.error(error)
                elif callback:
                    try:
                        callback(result)
                    except Exception as error:
                        self.error(error)
                self.update_counts()
        self.after(80, self.poll)

    def require_project(self):
        if self.busy:
            return False
        if self.project is None:
            messagebox.showinfo("Choose project", "Choose the OZtapM project folder first.", parent=self)
            return False
        return True

    def choose_project(self):
        if self.busy:
            return
        folder = filedialog.askdirectory(title="Choose OZtapM project folder", parent=self)
        if folder:
            self.set_project(Path(folder))

    def set_project(self, path):
        if self.pending and not messagebox.askyesno("Switch project?", "Clear the current import list and switch projects?", parent=self):
            return
        try:
            project = Project(path, self.worker_log)
        except Exception as error:
            self.error(error)
            return
        self.project = project
        self.project_text.set(str(project.root))
        self.last_backup = None
        self.archive.set("")
        self.extra_archive.set("")
        self.attach_release.set(False)
        self.clear_source_preview()
        self.clear_version_check()
        self.pending.clear()
        self.refresh_local_labels(set_next=True)
        self.read_inbox()
        self.redraw()
        self.log(f"Project: {project.root}. No files changed.")

    def add_files(self):
        if self.require_project():
            paths = filedialog.askopenfilenames(title="Select Rust changes to apply", initialdir=str(self.project.root / "updates"),
                                               filetypes=[("Rust source files", "*.rs")], parent=self)
            if paths:
                self.import_paths([Path(path) for path in paths])

    def add_folder(self):
        if self.require_project():
            path = filedialog.askdirectory(title="Choose update files folder", parent=self)
            if path:
                self.import_paths([Path(path)])

    def load_updates(self):
        if self.require_project():
            try:
                self.read_inbox()
                self.redraw()
            except Exception as error:
                self.error(error)

    def refresh_local_labels(self, *, set_next=False):
        if not self.project:
            return
        overview = local_overview(self.project)
        self.local_source.set(f"Source declaration: {overview.source} (app/Cargo.toml — NOT the installed/build version)")
        self.local_zip.set(f"Latest local game ZIP: {overview.latest_zip}")
        self.local_portable.set(f"Installed / portable game: {overview.portable}")
        self.local_build.set(f"Build evidence: {overview.build_status}")
        if set_next:
            self.version.set(overview.next_tag)

    def read_inbox(self):
        changed, same = self.project.inbox_status()
        self.inbox_changed = len(changed)
        self.inbox_same = len(same)
        existing = {item.relative.casefold(): item for item in self.pending if item.status != "Same"}
        if changed:
            for item in self.project.ingest(changed, rust_only=True):
                previous = existing.get(item.relative.casefold())
                if previous and previous.incoming_hash == item.incoming_hash and previous.baseline_hash == item.baseline_hash:
                    item.selected = previous.selected
                existing[item.relative.casefold()] = item
        self.pending = list(existing.values())

    def refresh_project_status(self):
        if not self.require_project():
            return
        try:
            for item in self.pending:
                self.project.refresh(item)
            self.refresh_local_labels()
            self.read_inbox()
            self.redraw()
        except Exception as error:
            self.error(error)

    def archive_identical(self):
        if not self.require_project():
            return
        _, same = self.project.inbox_status()
        if not same:
            messagebox.showinfo("Inbox is clean", "No already-applied Rust files to archive.", parent=self)
            return
        if messagebox.askyesno("Archive identical copies?", f"Move {len(same)} already-applied Rust file(s) from updates/ into backups/update-history/?\n\nOnly byte-identical copies are moved. Pending changes and active source stay untouched.", parent=self):
            self.project.archive_already_applied()
            self.refresh_project_status()

    def import_paths(self, paths):
        if not self.require_project():
            return

        paths = [Path(path) for path in paths if Path(path).is_dir() or Path(path).suffix.lower() == ".rs"]
        if not paths:
            self.status.set("Only Rust (.rs) source files can be selected for Apply.")
            return

        def loaded(items):
            items = [item for item in items if item.status != "Same"]
            previous = {item.relative.casefold() for item in self.pending}
            conflicts = [item.relative for item in items if item.relative.casefold() in previous]
            if conflicts and not messagebox.askyesno("Replace imported versions?", "Replace existing entries in this review list?\n\n" + "\n".join(conflicts[:15]), parent=self):
                return
            keys = {item.relative.casefold() for item in items}
            self.pending = [item for item in self.pending if item.relative.casefold() not in keys] + items
            self.redraw()
            self.tabs.select(0)
            self.log(f"Compared {len(items)} files. Review destinations and diffs before Apply.")
        self.run("Reading and comparing Rust changes…", lambda: self.project.ingest(paths, rust_only=True), loaded)

    def redraw(self):
        self.pending = [item for item in self.pending if item.status != "Same"]
        self.tree.delete(*self.tree.get_children())
        for index, item in enumerate(self.pending):
            self.tree.insert("", "end", iid=str(index), values=("☑" if item.selected else "☐", item.status, item.relative, f"{item.size:,}", item.origin))
        self.show_diff()
        self.update_counts()

    def update_counts(self):
        selected = sum(i.selected and i.status != "Same" for i in self.pending)
        self.status.set(f"{len(self.pending)} pending Rust changes; {selected} selected.")
        if self.pending:
            self.next_step.set(f"NEXT: review the {len(self.pending)} Rust changes below, then Apply selected. Build only after applying what you need.")
        elif self.inbox_changed:
            self.next_step.set(f"{self.inbox_changed} pending Rust file(s) are still in updates/. Click Read updates/ to review them; clearing the list did not apply them.")
        else:
            suffix = f" {self.inbox_same} identical inbox copies can be archived." if self.inbox_same else ""
            self.next_step.set("Nothing to apply. Use Build & publish to build your current source." + suffix)
        if hasattr(self, "apply_button"):
            self.apply_button.configure(state="normal" if selected and not self.busy else "disabled")

    def toggle(self, event):
        if self.busy or self.tree.identify_column(event.x) != "#1":
            return
        row = self.tree.identify_row(event.y)
        if row:
            item = self.pending[int(row)]
            item.selected = not item.selected
            self.tree.set(row, "include", "☑" if item.selected else "☐")
            self.update_counts()

    def toggle_selected(self, _event):
        if not self.busy:
            for row in self.tree.selection():
                item = self.pending[int(row)]
                item.selected = not item.selected
                self.tree.set(row, "include", "☑" if item.selected else "☐")
            self.update_counts()
        return "break"

    def show_diff(self):
        self.diff.configure(state="normal")
        self.diff.delete("1.0", "end")
        selection = self.tree.selection()
        if selection and self.project:
            item = self.pending[int(selection[0])]
            try:
                target = safe_target(self.project.root, item.relative)
                if item.size > 1024 * 1024 or (target.exists() and target.stat().st_size > 1024 * 1024):
                    text = "Large file: text preview skipped. Comparison uses SHA-256.\n"
                elif item.source.suffix.lower() in TEXT_EXTENSIONS or item.source.name == ".gitignore":
                    old = target.read_text(encoding="utf-8-sig", errors="replace") if target.is_file() else ""
                    new = item.source.read_text(encoding="utf-8-sig", errors="replace")
                    lines = list(difflib.unified_diff(old.splitlines(True), new.splitlines(True), fromfile="current/" + item.relative, tofile="update/" + item.relative))
                    text = "".join(lines[:6000]) or ("Contents are identical.\n" if item.status == "Same" else "No line-level differences; hash changes may be encoding or line endings.\n")
                    if len(lines) > 6000:
                        text += "\n[Preview truncated; full imported file will be applied.]\n"
                else:
                    text = "Binary file — compare hashes and size.\n"
                self.diff.insert("end", f"{item.status}: {item.relative}\nCurrent:  {item.baseline_hash or '(new file)'}\nImported: {item.incoming_hash}\n\n")
                for line in text.splitlines(True):
                    tag = "add" if line.startswith("+") else "remove" if line.startswith("-") else ""
                    self.diff.insert("end", line, tag)
            except Exception as error:
                self.diff.insert("end", str(error))
        self.diff.configure(state="disabled")

    def recheck(self):
        if self.require_project():
            def work():
                for item in self.pending:
                    self.project.refresh(item)
            self.run("Rechecking current project files…", work, lambda _: self.redraw())

    def edit_destination(self):
        if not self.require_project() or len(self.tree.selection()) != 1:
            return
        item = self.pending[int(self.tree.selection()[0])]
        result = simpledialog.askstring("Project-relative destination", "Example: app/src/main.rs or src/mania_play.rs\nThis changes only the review list, not a project file.", initialvalue=item.relative, parent=self)
        if result:
            try:
                relative = result.replace("\\", "/")
                if Path(relative).suffix.lower() != ".rs":
                    raise ManagerError("Only Rust (.rs) destinations are allowed in this review list.")
                if any(other is not item and other.relative.casefold() == relative.casefold() for other in self.pending):
                    raise ManagerError("Another imported file already targets that destination.")
                self.project.refresh(item, relative)
                self.redraw()
            except Exception as error:
                self.error(error)

    def remove(self):
        if not self.busy:
            selected = {int(index) for index in self.tree.selection()}
            self.pending = [item for index, item in enumerate(self.pending) if index not in selected]
            self.redraw()

    def clear(self):
        if not self.busy:
            self.pending.clear()
            self.redraw()

    def apply(self):
        if not self.require_project():
            return
        selected = [item for item in self.pending if item.selected and item.status != "Same"]
        if not selected:
            messagebox.showinfo("Nothing selected", "Import files and select at least one change.", parent=self)
            return
        scripts = [i.relative for i in selected if Path(i.relative).suffix.lower() in {".py", ".bat", ".ps1"}]
        text = f"Replace/add {len(selected)} files in:\n{self.project.root}\n\nA backup of only changed files will be created first. No deletion of unrelated files; no build or upload.\n\nReview AI code before applying: Cargo builds can execute build.rs."
        if scripts:
            text += "\n\nIncludes helper scripts:\n" + "\n".join(scripts[:8])
        if not messagebox.askyesno("Apply reviewed updates?", text, parent=self):
            return

        def applied(backup):
            self.invalidate_version_check()
            self.last_backup = backup
            for item in selected:
                self.project.refresh(item)
            self.refresh_local_labels()
            self.read_inbox()
            self.redraw()
            messagebox.showinfo("Ready to build", f"Applied {len(selected)} Rust changes. Matching inbox files were archived outside updates/.\nBackup: {backup}\n\nNext: open Build & publish and choose 32-bit or 64-bit. Applying source does not rebuild the game.", parent=self)
        self.run("Backing up changed files and applying updates…", lambda: self.project.apply(selected), applied)

    def restore(self):
        if not self.require_project():
            return
        directory = filedialog.askdirectory(title="Choose manager backup containing manifest.json", initialdir=str(self.last_backup or self.project.root / "backups"), parent=self)
        if directory and messagebox.askyesno("Restore backup?", "Restore files changed by this update and remove its newly added files?\n\nFiles edited since applying will NOT be overwritten.", parent=self):
            def restored(_):
                self.invalidate_version_check()
                self.refresh_local_labels()
                self.recheck()
            self.run("Restoring backup…", lambda: self.project.restore(Path(directory)), restored)

    def inventory(self):
        if not self.require_project():
            return

        def scanned(rows):
            window = tk.Toplevel(self)
            window.title(f"Current project files — {len(rows)}")
            window.geometry("950x550")
            text = ScrolledText(window, font=("Consolas", 10), wrap="none")
            text.pack(fill="both", expand=True)
            text.insert("end", "SHA-256 (first 16)   Bytes       Project path\n\n" + "\n".join(rows))
            text.configure(state="disabled")
        def work():
            return [f"{sha256(p)[:16]}   {p.stat().st_size:10,}   {p.relative_to(self.project.root).as_posix()}" for p in self.project.source_files()]
        self.run("Checking source and embedded build files…", work, scanned)

    def open_source_tab(self):
        self.tabs.select(2)

    def open_versions_tab(self):
        self.tabs.select(3)

    def invalidate_version_check(self, *_args):
        if self.version_report is not None:
            self.version_report = None
            self.version_context = None
            self.version_summary.set("Settings changed. The displayed report is an old snapshot — check again.")

    def clear_version_check(self):
        self.version_report = None
        self.version_context = None
        self.version_output.configure(state="normal")
        self.version_output.delete("1.0", "end")
        self.version_output.configure(state="disabled")
        self.version_summary.set("Check versions before deciding whether to update or publish.")

    def current_version_context(self):
        return (self.repo.get(), self.version_branch.get(), self.version.get(), self.archive.get(), self.extra_archive.get())

    def compare_versions(self):
        if not self.require_project():
            return
        context = self.current_version_context()
        repo, branch, tag, first, second = context
        paths = tuple(Path(value) for value in (first, second) if value)
        self.clear_version_check()

        def compared(report):
            self.version_output.configure(state="normal")
            self.version_output.insert("end", report.text)
            self.version_output.configure(state="disabled")
            if context == self.current_version_context():
                self.version_report = report
                self.version_context = context
                self.version_summary.set(f"Checked {report.checked_at} — {report.differences} source differences; {len(report.warnings)} warnings. No changes made.")
            else:
                self.version_summary.set("Settings changed during the check; this is an old snapshot. Check again.")
            self.log(f"Read-only version check: {report.repo} / {report.branch}; local {report.local or 'unknown'}, release {report.stable or 'none'}, suggested {report.suggested or 'manual'}.")
        self.run("Checking local versions, GitHub releases/tags and source files…",
                 lambda: check_versions(self.project, repo, branch, tag, paths), compared)

    def use_suggested_version(self):
        if not self.require_project():
            return
        report = self.version_report
        if report is None or self.version_context != self.current_version_context() or not report.suggested:
            messagebox.showinfo("Check versions first", "Run a fresh version check to get an unused-tag suggestion.", parent=self)
            return
        text = (f"Set the planned build/release tag to {report.suggested}?\n\n"
                "This changes only the manager's version field. It does NOT edit source versions, create tags, publish, or change an existing ZIP. Rebuild a ZIP whose embedded version no longer matches.\n\n"
                "This is an optional suggestion from a snapshot, not proof your code is ready. Choose a minor/major version manually if appropriate.")
        if messagebox.askyesno("Use suggested release tag?", text, parent=self):
            self.version.set(report.suggested)
            self.log(f"Planned tag set to {report.suggested}; no project files changed.")

    def review_checked_source(self):
        if not self.require_project():
            return
        try:
            repo = repository(self.repo.get())
        except Exception as error:
            self.error(error)
            return
        branch = self.version_report.branch if self.version_report else self.version_branch.get()
        if (repo, branch) != (self.source_repo.get(), self.source_branch.get()):
            self.clear_source_preview()
        self.source_repo.set(repo)
        self.source_branch.set(branch)
        self.open_source_tab()

    def clear_source_preview(self):
        self.source_preview = None
        self.source_selected.clear()
        self.source_tree.delete(*self.source_tree.get_children())
        self.source_summary.set("Preview first; no files are selected automatically.")

    def preview_source_changes(self):
        if not self.require_project():
            return
        repo, branch = self.source_repo.get(), self.source_branch.get()
        self.clear_source_preview()

        def compared(preview):
            self.source_preview = preview
            self.source_repo.set(preview.repo)
            self.source_branch.set(preview.branch)
            for index, change in enumerate(preview.changes):
                self.source_tree.insert("", "end", iid=str(index), values=("☐", change.status, change.relative, f"{change.size:,}"))
            self.source_counts()
            self.log(f"Source preview: {preview.repo} / {preview.branch} at {preview.head[:12]}; {len(preview.changes)} changes.")
            for reason in preview.skipped:
                self.log(f"Skipped source file: {reason}")
            if preview.skipped:
                messagebox.showwarning("Some source files excluded", f"{len(preview.skipped)} file(s) excluded. Check the activity log before publishing. Secret detection is best-effort, not a guarantee.", parent=self)
        self.run("Comparing local source against GitHub (read-only)…", lambda: preview_source(self.project, repo, branch), compared)

    def source_counts(self):
        if self.source_preview:
            preview = self.source_preview
            self.source_summary.set(f"{preview.repo} / {preview.branch} @ {preview.head[:12]} — {len(preview.changes)} changes, {len(self.source_selected)} selected; {len(preview.skipped)} excluded.")

    def select_sources(self, selected):
        if self.busy or not self.source_preview:
            return
        self.source_selected = set(range(len(self.source_preview.changes))) if selected else set()
        for row in self.source_tree.get_children():
            self.source_tree.set(row, "include", "☑" if int(row) in self.source_selected else "☐")
        self.source_counts()

    def toggle_source(self, event):
        if self.busy or self.source_tree.identify_column(event.x) != "#1":
            return
        row = self.source_tree.identify_row(event.y)
        if row:
            self.flip_source(row)

    def flip_source(self, row):
        index = int(row)
        if index in self.source_selected:
            self.source_selected.remove(index)
        else:
            self.source_selected.add(index)
        self.source_tree.set(row, "include", "☑" if index in self.source_selected else "☐")
        self.source_counts()

    def toggle_source_rows(self, _event):
        if not self.busy:
            for row in self.source_tree.selection():
                self.flip_source(row)
        return "break"

    def upload_source(self):
        if not self.require_project():
            return
        try:
            preview = self.source_preview
            if not preview or not self.source_selected:
                raise ManagerError("Preview source changes and select files to publish first.")
            if repository(self.source_repo.get()) != preview.repo or self.source_branch.get().strip() != preview.branch:
                raise ManagerError("Repository or branch changed. Preview source changes again.")
            selected = [preview.changes[index] for index in sorted(self.source_selected)]
            message = self.commit_message.get().strip()
            if not message or len(message) > 200 or any(ord(char) < 32 for char in message):
                raise ManagerError("Enter a one-line commit message, at most 200 characters.")
        except Exception as error:
            self.error(error)
            return
        names = "\n".join(change.relative for change in selected[:20])
        if len(selected) > 20:
            names += f"\n… and {len(selected) - 20} more (see preview table)"
        text = (f"Publish {len(selected)} source file(s) as a GitHub commit?\n\n"
                f"Repository: {preview.repo}\nBranch: {preview.branch}\nMessage: {message}\n\n{names}\n\n"
                "This updates the remote branch. On a PUBLIC repo these files are public. Review code, credentials and asset permissions first.\n\n"
                "Remote-only files are kept. No game release/tag is created; local Git history/index is untouched. A local snapshot will be saved.")
        if not messagebox.askyesno("Confirm source publication", text, parent=self):
            return

        def published(url):
            self.invalidate_version_check()
            self.clear_source_preview()
            if messagebox.askyesno("Source published", f"Source commit published:\n{url}\n\nOpen it in your browser?", parent=self):
                webbrowser.open(url)
        self.run("Uploading selected source and updating GitHub branch…", lambda: publish_source(self.project, preview, selected, message), published)

    def choose_archive(self, extra=False):
        if self.require_project():
            path = filedialog.askopenfilename(title="Choose a Windows game ZIP (win32 or win64)", initialdir=str(self.project.root / "release"), filetypes=[("Windows ZIP", "*.zip")], parent=self)
            if path:
                (self.extra_archive if extra else self.archive).set(path)

    def check_github(self):
        if not self.require_project():
            return
        repo = self.repo.get()

        def checked(data):
            text = f"Account: {data['account']}\nRepository: {data['nameWithOwner']}\nVisibility: {data['visibility']}\nPermission: {data['viewerPermission']}"
            self.log(text)
            messagebox.showinfo("GitHub access", text, parent=self)
        self.run("Checking GitHub CLI access…", lambda: github_status(self.project, repo), checked)

    def build(self, architecture="win64"):
        if not self.require_project():
            return
        try:
            tag = version_tag(self.version.get())
            if architecture not in BUILD_TARGETS:
                raise ManagerError("Choose a 32-bit or 64-bit Windows game build.")
            triple, label, _, _ = BUILD_TARGETS[architecture]
        except Exception as error:
            self.error(error)
            return
        unapplied = any(i.status != "Same" for i in self.pending)
        text = f"Build the CURRENT ON-DISK project as {tag} — {label}?\n\nTarget: {triple}\nZIP: release/OZtapM-{architecture}_{tag}_*.zip\n\nCreates a small source backup, runs Cargo, and packages the EXE + bundled assets/skins. Previous ZIPs and the other architecture's output are kept. No upload.\n\nRequires MSVC x86/x64 Build Tools and Windows SDK. The first build may download the selected Rust target.\n\nBuild only code you trust: Cargo can execute build scripts."
        if architecture == "win32":
            text += "\n\nx86 game updates are manual; the current in-game updater selects x64 assets."
        if unapplied:
            text += "\n\nWARNING: there are unapplied Rust changes in the list. This build will NOT include them. Cancel and Apply first if you want those changes."
        if not messagebox.askyesno("Build Windows release?", text, parent=self):
            return
        def built(path):
            self.archive.set(str(path))
            self.refresh_local_labels()
        self.run(f"Building {label} with Cargo and packing the Windows ZIP…",
                 lambda: build_release(self.project, tag, architecture=architecture), built)

    def publish(self):
        if not self.require_project():
            return
        try:
            tag, repo = version_tag(self.version.get()), repository(self.repo.get())
            archives = [Path(value) for value in (self.archive.get(), self.extra_archive.get()) if value]
            if not archives or any(not path.is_file() for path in archives):
                raise ManagerError("Build a Windows ZIP or choose an existing one first.")
            architectures = [upload_architecture(path) for path in archives]
            if len(set(architectures)) != len(architectures):
                raise ManagerError("Choose at most one ZIP per architecture (one win32 and/or one win64).")
            for path in archives:
                validate_release(path, tag, require_marker=False)
        except Exception as error:
            self.error(error)
            return
        label = " + ".join("x86 (32-bit)" if arch == "32" else "x64 (64-bit)" for arch in sorted(architectures))
        title = self.release_title.get().strip() or f"OZtapM {tag} - Windows {label}"
        attach = self.attach_release.get()
        action = "Attach ZIP(s) to the EXISTING release? Its title, draft/public and latest status stay unchanged." if attach else "Create and publish a NEW release? A new tag may be created on the remote default branch."
        text = f"{action}\n\nRepository: {repo}\nVersion: {tag}\nArchitecture: {label}"
        if not attach:
            text += f"\nTitle: {title}"
        text += "\nZIP(s):\n" + "\n".join(map(str, archives))
        text += "\n\nOn a PUBLIC release, everyone can download these files. ZIPs without version markers get stamped copies; originals stay unchanged. Source changes on this PC are NOT pushed.\n\nExisting assets are never overwritten. x86 uses manual game updates."
        if not attach and architectures == ["32"]:
            text += "\n\nA new x86-only release will NOT be marked latest, to protect the x64 updater."
        if not messagebox.askyesno("Confirm GitHub publication", text, parent=self):
            return

        def published(url):
            self.invalidate_version_check()
            result = "ZIP(s) attached; release visibility unchanged" if attach else "Release published"
            if messagebox.askyesno("Upload complete", f"{result}:\n{url}\n\nOpen it in your browser?", parent=self):
                webbrowser.open(url)
        self.run("Uploading Windows game ZIP(s)…", lambda: publish_release(self.project, repo, tag, title, archives, attach=attach), published)

    def close(self):
        if self.busy:
            messagebox.showwarning("Operation in progress", "Wait for the current operation to finish before closing. Builds and uploads must not be interrupted mid-operation.", parent=self)
            return
        if self.drop:
            self.drop.close()
        self.destroy()


if __name__ == "__main__":
    Manager().mainloop()
