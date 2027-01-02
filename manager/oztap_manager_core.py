"""OZtapM project manager backend. Python 3.11+, standard library only.

Importing this module never applies files, builds, signs in, or contacts GitHub.
All writes stay in the chosen project. Tests use disposable fixture projects.
"""
from __future__ import annotations

import hashlib
import base64
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import time
import uuid
import zipfile
from urllib.parse import quote
from dataclasses import dataclass
from typing import Callable

DEFAULT_REPO = "threeveezero/OZtapM-Rust"
TRIPLE = "x86_64-pc-windows-msvc"
BUILD_TARGETS = {
    "win64": (TRIPLE, "64-bit (x64)", "64-bit Windows 10 or 11", 0x8664),
    "win32": ("i686-pc-windows-msvc", "32-bit (x86)", "Windows 10 x86 or compatible 64-bit Windows", 0x014C),
}
MAX_FILE = 64 * 1024 * 1024
MAX_IMPORT = 512 * 1024 * 1024
MAX_FILES = 5000
SKIP_DIRS = {"target", "release", "dist", "backups", "backup", "backup_before_update",
             "oztap data", "oztapm-data", "profiles", "__pycache__", "node_modules"}
ROOT_FILES = {"cargo.toml", "cargo.lock", "readme.md", "readme.txt", "license",
              "license.md", "license.txt", ".gitignore", "rust-toolchain.toml"}
TEXT_EXTENSIONS = {".rs", ".wgsl", ".toml", ".lock", ".bat", ".py", ".ps1", ".md", ".txt", ".rc"}
IMPORT_EXTENSIONS = TEXT_EXTENSIONS | {".png", ".ogg", ".jpg", ".jpeg", ".ico", ".ttf"}


class ManagerError(Exception):
    """An actionable, user-facing error."""


def stamp() -> str:
    return time.strftime("%Y%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:8]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def relative_name(value: str) -> str:
    value = value.replace("\\", "/")
    if not value or value.startswith("/"):
        raise ManagerError(f"Not a relative file path: {value!r}")
    parts = value.removesuffix("/").split("/")
    for part in parts:
        if (not part or part in {".", ".."} or part.endswith((".", " "))
                or re.search(r'[<>:"|?*\x00-\x1f]', part)
                or re.match(r"^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)", part, re.I)):
            raise ManagerError(f"Unsafe file path: {value!r}")
    return "/".join(parts)


def allowed_destination(value: str) -> str:
    value = relative_name(value)
    lower = value.lower()
    parts = lower.split("/")
    if any(p in SKIP_DIRS or p in {".git", ".manager", "updates"} for p in parts):
        raise ManagerError(f"Not a project source destination: {value}")
    if len(parts) == 1:
        if lower in ROOT_FILES or Path(lower).suffix in {".bat", ".py", ".ps1", ".md", ".txt"}:
            return value
    if lower in {"app/cargo.toml", "app/build.rs", "app/app.rc", ".cargo/config.toml"}:
        return value
    if any(lower.startswith(prefix) for prefix in ("src/", "app/src/", "app/assets/", "examples/", "tests/")):
        return value
    raise ManagerError(f"Unsupported destination: {value}. Use src/, app/src/, app/assets/, tests/, or a root helper file.")


def is_link(path: Path) -> bool:
    return path.is_symlink() or bool(getattr(path.lstat(), "st_file_attributes", 0) & 0x400)


def safe_target(root: Path, relative: str) -> Path:
    relative = allowed_destination(relative)
    target = root.joinpath(*relative.split("/"))
    cursor = target
    while cursor != root:
        if cursor.exists() or cursor.is_symlink():
            if is_link(cursor):
                raise ManagerError(f"Refusing a linked/junction destination: {relative}")
        cursor = cursor.parent
    if not target.resolve().is_relative_to(root):
        raise ManagerError(f"Destination leaves the project: {relative}")
    return target


def project_root(path: Path | str) -> Path:
    root = Path(path).resolve()
    if not (root / "Cargo.toml").is_file() or not (root / "app/src/main.rs").is_file():
        raise ManagerError("Choose the OZtapM project folder containing Cargo.toml and app/src/main.rs.")
    return root


def private_folder(root: Path, relative: str) -> Path:
    """Do not let a pre-existing junction redirect manager writes elsewhere."""
    folder = root
    for part in relative.split("/"):
        folder = folder / part
        if folder.exists() or folder.is_symlink():
            if is_link(folder) or not folder.is_dir():
                raise ManagerError(f"Manager folder is linked or is not a directory: {folder}")
        else:
            folder.mkdir()
    return folder


def atomic_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(".tmp-" + uuid.uuid4().hex[:12])
    try:
        with temporary.open("xb") as output:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def atomic_copy(source: Path, target: Path) -> None:
    atomic_bytes(target, source.read_bytes())


def json_file(path: Path, data: dict) -> None:
    atomic_bytes(path, json.dumps(data, indent=2).encode("utf-8"))


def walk_files(folder: Path):
    """Never follow junctions or crawl build output / historical update trees."""
    if is_link(folder):
        raise ManagerError(f"Linked folders are not imported: {folder}")
    for directory, dirs, files in os.walk(folder, followlinks=False):
        base = Path(directory)
        dirs[:] = sorted(d for d in dirs if not d.startswith(".")
                         and d.lower() not in SKIP_DIRS
                         and not d.lower().startswith(("applied_", "old-", "src-backup"))
                         and not is_link(base / d))
        for name in sorted(files):
            path = base / name
            if not is_link(path):
                yield path


@dataclass
class PendingFile:
    source: Path
    relative: str
    incoming_hash: str
    baseline_hash: str | None
    size: int
    origin: str
    selected: bool = True

    @property
    def status(self) -> str:
        if self.baseline_hash is None:
            return "New"
        return "Same" if self.baseline_hash == self.incoming_hash else "Modified"


class Project:
    def __init__(self, root: Path | str, log: Callable[[str], None] = print):
        self.root = project_root(root)
        self.log = log

    def destination(self, hint: str, data: bytes) -> str:
        hint = relative_name(hint)
        parts = hint.split("/")
        while len(parts) > 1 and parts[0].lower() in {self.root.name.lower(), "updates", "update"}:
            parts.pop(0)
        hint = "/".join(parts)
        if len(parts) > 1:
            return allowed_destination(hint)
        name = parts[0]
        suffix = Path(name).suffix.lower()
        if name.lower() == "cargo.toml":
            import tomllib
            try:
                manifest = tomllib.loads(data.decode("utf-8-sig"))
            except (ValueError, UnicodeError) as error:
                raise ManagerError(f"Invalid Cargo.toml: {error}") from error
            if "workspace" in manifest or manifest.get("package", {}).get("name") == "oztapm-engine":
                return "Cargo.toml"
            if manifest.get("package", {}).get("name") == "oztapm-app":
                return "app/Cargo.toml"
            raise ManagerError("Ambiguous Cargo.toml. Supply it inside app/ or a project-structured ZIP.")
        if suffix == ".rs":
            if name == "build.rs":
                return "app/build.rs"
            engine, app = self.root / "src" / name, self.root / "app/src" / name
            if engine.exists() and app.exists():
                raise ManagerError(f"Ambiguous Rust file {name}. Supply its src/ or app/src/ folder.")
            return "src/" + name if engine.exists() or name == "lib.rs" or name.startswith("mania_") else "app/src/" + name
        if suffix == ".wgsl":
            return "app/src/" + name
        if suffix == ".ogg":
            return "app/assets/sounds/" + name
        if suffix in {".png", ".jpg", ".jpeg", ".ico"}:
            return "app/assets/" + name
        if suffix == ".ttf":
            return "app/assets/fonts/" + name
        if name == "app.rc":
            return "app/app.rc"
        return allowed_destination(name)

    def _file_hint(self, path: Path) -> str:
        inbox = self.root / "updates"
        if path.is_relative_to(inbox):
            return path.relative_to(inbox).as_posix()
        # Preserve explicit app/src, app/assets, src and examples subtrees,
        # even when files were dropped individually rather than as a folder.
        parts = path.parts
        for index in range(len(parts) - 2, -1, -1):
            if parts[index].lower() == "app" and parts[index + 1].lower() in {"src", "assets"}:
                return "/".join(parts[index:])
        for index in range(len(parts) - 2, -1, -1):
            if parts[index].lower() in {"src", "examples"}:
                return "/".join(parts[index:])
        return path.name

    def ingest(self, paths: list[Path], *, rust_only: bool = False) -> list[PendingFile]:
        """Snapshot imports outside the pending-updates inbox. Originals untouched."""
        incoming = private_folder(self.root, ".oztapm-manager/incoming") / stamp()
        entries: list[tuple[str, bytes, str]] = []
        total = 0

        def add(hint: str, data: bytes, origin: str):
            nonlocal total
            if rust_only and Path(hint).suffix.lower() != ".rs":
                return
            total += len(data)
            if len(data) > MAX_FILE or total > MAX_IMPORT or len(entries) >= MAX_FILES:
                raise ManagerError("Update import is too large (64 MB/file, 512 MB total, 5000 files).")
            entries.append((self.destination(hint, data), data, origin))

        for path in paths:
            path = Path(path).absolute()
            if not path.exists() or is_link(path):
                raise ManagerError(f"Missing or linked input: {path}")
            if path.is_dir():
                for child in walk_files(path):
                    if rust_only and child.suffix.lower() != ".rs":
                        continue
                    if child.suffix.lower() not in IMPORT_EXTENSIONS and child.name.lower() not in ROOT_FILES:
                        continue
                    if child.stat().st_size > MAX_FILE:
                        raise ManagerError(f"Update file exceeds 64 MB: {child}")
                    hint = child.relative_to(path).as_posix()
                    if path.name.lower() in {"src", "app", "examples", "tests"}:
                        hint = path.name + "/" + hint
                        if path.name.lower() == "src" and path.parent.name.lower() == "app":
                            hint = "app/" + hint
                    add(hint, child.read_bytes(), str(child))
            elif path.suffix.lower() == ".zip":
                with zipfile.ZipFile(path) as archive:
                    if len(archive.infolist()) > MAX_FILES:
                        raise ManagerError("Too many files in update ZIP.")
                    for info in archive.infolist():
                        relative_name(info.filename)
                        if stat.S_IFMT(info.external_attr >> 16) == stat.S_IFLNK:
                            raise ManagerError("Update ZIPs may not contain links.")
                        if info.is_dir():
                            continue
                        if rust_only and Path(info.filename).suffix.lower() != ".rs":
                            continue
                        if info.file_size > MAX_FILE or total + info.file_size > MAX_IMPORT:
                            raise ManagerError("Update ZIP exceeds the import size limit.")
                        add(info.filename, archive.read(info), f"{path.name}: {info.filename}")
            else:
                if rust_only and path.suffix.lower() != ".rs":
                    continue
                if path.stat().st_size > MAX_FILE:
                    raise ManagerError(f"Update file exceeds 64 MB: {path}")
                add(self._file_hint(path), path.read_bytes(), str(path))
        if not entries:
            raise ManagerError("No Rust (.rs) changes found." if rust_only else "No supported update files found.")
        # Do not resolve duplicate paths silently; the user must choose which
        # version to import. Windows destinations are case-insensitive.
        names = [name.casefold() for name, _, _ in entries]
        if len(set(names)) != len(names):
            raise ManagerError("Two imported files target the same destination. Import one version at a time.")
        pending = []
        for relative, data, origin in entries:
            target = safe_target(self.root, relative)
            if target.exists() and not target.is_file():
                raise ManagerError(f"Destination is not a file: {relative}")
            current = sha256(target) if target.is_file() else None
            saved = incoming.joinpath(*relative.split("/"))
            atomic_bytes(saved, data)
            digest = hashlib.sha256(data).hexdigest()
            pending.append(PendingFile(saved, relative, digest, current, len(data), origin, current != digest))
        return pending

    def refresh(self, item: PendingFile, relative: str | None = None) -> None:
        destination = allowed_destination(relative or item.relative)
        target = safe_target(self.root, destination)
        if target.exists() and not target.is_file():
            raise ManagerError(f"Destination is not a file: {destination}")
        item.relative = destination
        item.baseline_hash = sha256(target) if target.is_file() else None
        item.selected = item.status != "Same"

    def apply(self, items: list[PendingFile]) -> Path:
        selected = [item for item in items if item.selected and item.status != "Same"]
        if not selected:
            raise ManagerError("Select at least one modified or new file.")
        if len({i.relative.casefold() for i in selected}) != len(selected):
            raise ManagerError("Duplicate update destinations.")
        for item in selected:
            target = safe_target(self.root, item.relative)
            if sha256(item.source) != item.incoming_hash:
                raise ManagerError(f"Staged file changed. Import it again: {item.relative}")
            current = sha256(target) if target.is_file() else None
            if current != item.baseline_hash:
                raise ManagerError(f"Project file changed since comparison: {item.relative}. Click Recheck first.")
        backup = private_folder(self.root, "backups") / ("manager-" + stamp())
        backup.mkdir(parents=True, exist_ok=False)
        manifest = {"format": 1, "project": str(self.root), "state": "preparing", "files": []}
        # Back up every overwritten file before replacing the first one.
        for item in selected:
            if item.baseline_hash is not None:
                original = safe_target(self.root, item.relative)
                saved = backup / "files" / item.relative
                atomic_copy(original, saved)
                if sha256(saved) != item.baseline_hash:
                    raise ManagerError(f"File changed during backup: {item.relative}. No files applied.")
            manifest["files"].append({"path": item.relative, "before": item.baseline_hash,
                                      "after": item.incoming_hash, "attempted": False})
        manifest_path = backup / "manifest.json"
        manifest["state"] = "applying"
        json_file(manifest_path, manifest)
        try:
            for item, record in zip(selected, manifest["files"]):
                target = safe_target(self.root, item.relative)
                current = sha256(target) if target.is_file() else None
                if current != item.baseline_hash:
                    raise ManagerError(f"Project changed during apply: {item.relative}")
                record["attempted"] = True
                json_file(manifest_path, manifest)
                atomic_copy(item.source, target)
                self.log(f"Applied {item.relative}")
            manifest["state"] = "applied"
            json_file(manifest_path, manifest)
        except Exception as error:
            try:
                self.restore(backup)
            except Exception as rollback_error:
                raise ManagerError(f"Apply failed: {error}\nRollback also needs attention: {rollback_error}\nBackup: {backup}") from error
            raise ManagerError(f"Apply failed; previous files restored: {error}\nBackup: {backup}") from error
        self.log(f"Changed-file backup: {backup}")
        # A completed apply consumes only matching files in the updates inbox.
        # Archive outside the inbox; external dropped originals are never moved.
        self.archive_inbox_matches(selected)
        return backup

    def inbox_files(self) -> list[Path]:
        folder = self.root / "updates"
        try:
            linked = is_link(folder)
        except FileNotFoundError:
            return []
        if linked:
            raise ManagerError("Updates inbox is linked/junction; use a regular folder.")
        files = [path for path in walk_files(folder) if path.suffix.lower() == ".rs"]
        if len(files) > MAX_FILES:
            raise ManagerError("Too many pending Rust files in updates.")
        return files

    def inbox_status(self) -> tuple[list[Path], list[Path]]:
        changed, same = [], []
        for path in self.inbox_files():
            if path.stat().st_size > MAX_FILE:
                raise ManagerError(f"Pending file exceeds 64 MB: {path.name}")
            relative = self.destination(path.relative_to(self.root / "updates").as_posix(), path.read_bytes())
            target = safe_target(self.root, relative)
            (same if target.is_file() and sha256(path) == sha256(target) else changed).append(path)
        return changed, same

    def archive_inbox_matches(self, items: list[PendingFile]) -> list[Path]:
        """Best-effort cleanup AFTER success, never undo a successful apply."""
        expected = {item.relative.casefold(): item.incoming_hash for item in items}
        archived = []
        folder = None
        try:
            for path in self.inbox_files():
                name = path.relative_to(self.root / "updates").as_posix()
                relative = self.destination(name, path.read_bytes())
                digest = expected.get(relative.casefold())
                target = safe_target(self.root, relative)
                if not digest or sha256(path) != digest or not target.is_file() or sha256(target) != digest:
                    continue
                if folder is None:
                    folder = private_folder(self.root, "backups/update-history") / ("applied-" + stamp())
                saved = folder / name
                atomic_copy(path, saved)
                if sha256(saved) != digest or sha256(path) != digest:
                    raise ManagerError(f"Inbox file changed during archival: {name}")
                path.unlink()
                archived.append(saved)
                parent = path.parent
                while parent != self.root / "updates":
                    try:
                        parent.rmdir()
                    except OSError:
                        break
                    parent = parent.parent
        except Exception as error:
            self.log(f"Applied files are safe; inbox cleanup incomplete: {error}")
        return archived

    def archive_already_applied(self) -> int:
        _, same = self.inbox_status()
        items = []
        for path in same:
            relative = self.destination(path.relative_to(self.root / "updates").as_posix(), path.read_bytes())
            digest = sha256(path)
            items.append(PendingFile(path, relative, digest, digest, path.stat().st_size, str(path), False))
        return len(self.archive_inbox_matches(items))

    def restore(self, backup: Path) -> None:
        backups = private_folder(self.root, "backups")
        backup = Path(backup).resolve()
        if not backup.is_relative_to(backups) or backup == backups:
            raise ManagerError("Choose a manager backup inside this project's backups folder.")
        manifest_path = backup / "manifest.json"
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        if manifest.get("format") != 1 or manifest.get("project") != str(self.root):
            raise ManagerError("This backup belongs to a different project or format.")
        if manifest.get("state") == "restored":
            raise ManagerError("This backup has already been restored.")
        plan = []
        seen = set()
        for record in manifest["files"]:
            if not record["attempted"]:
                continue
            relative = allowed_destination(record["path"])
            if relative.casefold() in seen:
                raise ManagerError("Duplicate backup destinations.")
            seen.add(relative.casefold())
            target = safe_target(self.root, relative)
            current = sha256(target) if target.is_file() else None
            if current == record["before"]:
                continue  # The apply failed before this file was replaced.
            if current != record["after"]:
                raise ManagerError(f"Refusing to overwrite newer work: {relative}")
            saved = safe_target(backup / "files", relative)
            if (backup / "files").exists() and is_link(backup / "files"):
                raise ManagerError("The backup files folder may not be a link/junction.")
            if record["before"] is not None and (not saved.is_file() or sha256(saved) != record["before"]):
                raise ManagerError(f"Missing or altered backup: {relative}")
            plan.append((target, saved, record))
        # Validate all conflicts before restoring any file. Failed restores
        # remain retryable; already-restored entries are detected above.
        for target, saved, record in reversed(plan):
            if record["before"] is None:
                target.unlink()
            else:
                atomic_copy(saved, target)
            self.log(f"Restored {record['path']}")
        manifest["state"] = "restored"
        json_file(manifest_path, manifest)

    def source_files(self) -> list[Path]:
        found = []
        for name in ("src", "app/src", "app/assets", "examples", "tests"):
            folder = self.root / name
            if folder.is_dir():
                found.extend(walk_files(folder))
        for name in {"app/Cargo.toml", "app/build.rs", "app/app.rc", ".cargo/config.toml"}:
            path = self.root / name
            if path.is_file() and not is_link(path):
                found.append(path)
        found.extend(p for p in self.root.iterdir() if p.is_file() and not is_link(p)
                     and (p.name.lower() in ROOT_FILES or p.suffix.lower() in {".py", ".bat", ".ps1"}))
        return sorted(set(found))

    def source_backup(self) -> Path:
        target = private_folder(self.root, "backups") / ("source-manager-" + stamp() + ".zip")
        files = self.source_files()
        with zipfile.ZipFile(target, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
            for path in files:
                archive.write(path, path.relative_to(self.root).as_posix())
        self.log(f"Source-only backup: {target.name} ({target.stat().st_size / 1048576:.2f} MB; {len(files)} files)")
        return target


class Runner:
    def __init__(self, root: Path, log: Callable[[str], None] = print):
        self.root, self.log = root, log

    @staticmethod
    def executable(name: str) -> str:
        found = shutil.which(name + ".exe" if os.name == "nt" else name)
        if not found:
            raise ManagerError(f"{name} is missing. Install it and reopen the manager.")
        return found

    def capture(self, command: list[str], timeout: int = 90) -> str:
        try:
            result = subprocess.run(command, cwd=self.root, capture_output=True, text=True,
                                    encoding="utf-8", errors="replace", timeout=timeout,
                                    creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except subprocess.TimeoutExpired as error:
            raise ManagerError(f"Command timed out: {Path(command[0]).name}") from error
        if result.returncode:
            raise ManagerError((result.stderr or result.stdout or "Command failed.").strip())
        return result.stdout.strip()

    def stream(self, command: list[str], env: dict | None = None) -> None:
        self.log("> " + subprocess.list2cmdline(command))
        with subprocess.Popen(command, cwd=self.root, env=env, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace",
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as process:
            assert process.stdout is not None
            for line in process.stdout:
                self.log(line.rstrip())
            code = process.wait()
        if code:
            raise ManagerError(f"{Path(command[0]).name} failed (exit {code}). See the log above.")


SOURCE_EXTENSIONS = TEXT_EXTENSIONS | {
    ".json", ".yaml", ".yml", ".png", ".jpg", ".jpeg", ".tiff", ".ico",
    ".ttf", ".otf", ".ogg", ".wav", ".svg",
}
SOURCE_SECRET = re.compile(
    rb"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|"
    rb"(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})|"
    rb"AKIA[0-9A-Z]{16}"
)


@dataclass(frozen=True)
class SourceChange:
    relative: str
    size: int
    digest: str
    blob: str
    mode: str
    status: str


@dataclass(frozen=True)
class SourcePreview:
    repo: str
    branch: str
    head: str
    tree: str
    changes: tuple[SourceChange, ...]
    skipped: tuple[str, ...]


def branch_name(value: str) -> str:
    value = value.strip()
    if (not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._/-]{0,199}", value)
            or ".." in value or "//" in value or value.endswith(("/", "."))
            or any(part.startswith(".") or part.endswith(".lock") for part in value.split("/"))):
        raise ManagerError("Enter an existing branch such as main or feature/my-update.")
    return value


def git_blob(data: bytes) -> str:
    # Git's standard object identifier, for interoperability (not security).
    return hashlib.sha1(b"blob " + str(len(data)).encode("ascii") + b"\0" + data).hexdigest()


def source_data(project: Project, relative: str) -> bytes:
    relative = allowed_destination(relative)
    path = safe_target(project.root, relative)
    if (path.name.lower() not in ROOT_FILES and path.suffix.lower() not in SOURCE_EXTENSIONS):
        raise ManagerError(f"Not a supported source file: {relative}")
    if (any(part.startswith(".") for part in Path(relative).parts)
            and relative not in {".gitignore", ".cargo/config.toml"}):
        raise ManagerError(f"Hidden files are not published: {relative}")
    if not path.is_file() or path.stat().st_size > 8 * 1024 * 1024:
        raise ManagerError(f"Missing or oversized source file (8 MB limit): {relative}")
    data = path.read_bytes()
    if len(data) > 8 * 1024 * 1024:
        raise ManagerError(f"Source file exceeds 8 MB: {relative}")
    if SOURCE_SECRET.search(data):
        raise ManagerError(f"Possible credential/private key detected in {relative}. Remove it before publishing.")
    return data


def source_api(project: Project, runner: Runner, method: str, endpoint: str, payload: dict | None = None):
    gh = runner.executable("gh")
    command = [gh, "api", "--method", method, endpoint]
    if payload is None:
        return json.loads(runner.capture(command))
    folder = private_folder(project.root, ".oztapm-manager/source-api")
    temporary = folder / (uuid.uuid4().hex + ".json")
    try:
        json_file(temporary, payload)
        # Never echo request bodies or credentials into the GUI log.
        return json.loads(runner.capture([*command, "--input", str(temporary)], timeout=180))
    finally:
        temporary.unlink(missing_ok=True)


def source_head(project: Project, runner: Runner, repo: str, branch: str) -> str:
    data = source_api(project, runner, "GET", f"repos/{repo}/git/ref/heads/{quote(branch, safe='')}")
    return data["object"]["sha"]


def preview_source(project: Project, repo: str, branch: str = "", runner: Runner | None = None,
                   *, require_write: bool = True) -> SourcePreview:
    repo = repository(repo)
    runner = runner or Runner(project.root, project.log)
    status = github_status(project, repo, runner)
    if require_write and status["viewerPermission"] not in {"ADMIN", "MAINTAIN", "WRITE"}:
        raise ManagerError("Your GitHub account does not have write access to this repository.")
    if not branch.strip():
        metadata = source_api(project, runner, "GET", f"repos/{repo}")
        branch = metadata["default_branch"]
    branch = branch_name(branch)
    head = source_head(project, runner, repo, branch)
    commit = source_api(project, runner, "GET", f"repos/{repo}/git/commits/{head}")
    tree = commit["tree"]["sha"]
    remote_tree = source_api(project, runner, "GET", f"repos/{repo}/git/trees/{tree}?recursive=1")
    if remote_tree.get("truncated"):
        raise ManagerError("Remote source tree is too large to preview completely; nothing will be uploaded.")
    remote = {entry["path"]: entry for entry in remote_tree["tree"]}
    changes, skipped = [], []
    total = 0
    for path in project.source_files():
        relative = path.relative_to(project.root).as_posix()
        try:
            data = source_data(project, relative)
        except ManagerError as error:
            skipped.append(str(error))
            continue
        entry = remote.get(relative)
        parents = Path(relative).parents
        if any(parent.as_posix() in remote and remote[parent.as_posix()]["type"] != "tree"
               for parent in parents if parent.as_posix() != "."):
            skipped.append(f"Remote parent is a file/link/submodule: {relative}")
            continue
        if entry and (entry["type"] != "blob" or entry["mode"] not in {"100644", "100755"}):
            skipped.append(f"Remote destination is not a regular file: {relative}")
            continue
        blob = git_blob(data)
        if entry and entry["sha"] == blob:
            continue
        total += len(data)
        if total > 50 * 1024 * 1024 or len(changes) >= 500:
            raise ManagerError("Source preview exceeds 50 MB or 500 changes. Use a Git client for this upload.")
        changes.append(SourceChange(relative, len(data), hashlib.sha256(data).hexdigest(), blob,
                                    entry["mode"] if entry else "100644", "Modified" if entry else "New"))
    return SourcePreview(repo, branch, head, tree, tuple(changes), tuple(skipped))


def publish_source(project: Project, preview: SourcePreview, selected: list[SourceChange], message: str,
                   runner: Runner | None = None) -> str:
    message = message.strip()
    if not message or len(message) > 200 or any(ord(char) < 32 for char in message):
        raise ManagerError("Enter a one-line commit message, at most 200 characters.")
    if (not selected or len(set(change.relative for change in selected)) != len(selected)
            or any(change not in preview.changes for change in selected)):
        raise ManagerError("Select source changes from a fresh preview.")
    repo, branch = repository(preview.repo), branch_name(preview.branch)
    runner = runner or Runner(project.root, project.log)
    if source_head(project, runner, repo, branch) != preview.head:
        raise ManagerError("The GitHub branch changed since preview. Preview again before publishing.")
    snapshots = []
    for change in selected:
        data = source_data(project, change.relative)
        if hashlib.sha256(data).hexdigest() != change.digest:
            raise ManagerError(f"Local file changed since preview: {change.relative}. Preview again.")
        snapshots.append(data)
    # Keep a local record of exactly what was confirmed before sending bytes.
    backup = private_folder(project.root, "backups") / ("source-publish-" + stamp())
    backup.mkdir()
    for change, data in zip(selected, snapshots):
        atomic_bytes(backup / "files" / change.relative, data)
    audit = {"repo": repo, "branch": branch, "parent": preview.head,
             "message": message, "state": "uploading", "files": [c.relative for c in selected]}
    json_file(backup / "publish.json", audit)
    entries = []
    for change, data in zip(selected, snapshots):
        blob = source_api(project, runner, "POST", f"repos/{repo}/git/blobs",
                          {"content": base64.b64encode(data).decode("ascii"), "encoding": "base64"})
        if blob["sha"] != change.blob:
            raise ManagerError("GitHub blob identifier mismatch. No branch update was requested.")
        entries.append({"path": change.relative, "mode": change.mode, "type": "blob", "sha": blob["sha"]})
        project.log(f"Uploaded source blob: {change.relative}")
    tree = source_api(project, runner, "POST", f"repos/{repo}/git/trees",
                      {"base_tree": preview.tree, "tree": entries})
    commit = source_api(project, runner, "POST", f"repos/{repo}/git/commits",
                        {"message": message, "tree": tree["sha"], "parents": [preview.head]})
    audit.update(state="commit-created", commit=commit["sha"])
    json_file(backup / "publish.json", audit)
    # Check again immediately before the update. force=False also rejects
    # a concurrent divergent commit between this GET and the PATCH.
    if source_head(project, runner, repo, branch) != preview.head:
        raise ManagerError(f"GitHub branch changed during upload. Nothing pushed; preview again. Audit: {backup}")
    endpoint = f"repos/{repo}/git/refs/heads/{quote(branch, safe='')}"
    try:
        source_api(project, runner, "PATCH", endpoint, {"sha": commit["sha"], "force": False})
    except Exception as error:
        raise ManagerError(f"Branch update was not confirmed. It may be protected, or the connection failed. "
                           f"Check https://github.com/{repo}/commit/{commit['sha']} and the branch before retrying. "
                           f"Audit: {backup}\n{error}") from error
    audit["state"] = "published"
    json_file(backup / "publish.json", audit)
    url = f"https://github.com/{repo}/commit/{commit['sha']}"
    project.log(f"Published source commit: {url}")
    return url


def version_tag(value: str) -> str:
    value = value.strip()
    if not re.fullmatch(r"v[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}", value):
        raise ManagerError("Use a numeric version tag such as v0.1.1.")
    return value


def numeric_version(value: str) -> tuple[int, int, int] | None:
    """Stable numeric versions only; v0.10.0 is newer than v0.9.0."""
    if not re.fullmatch(r"v?[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}", value):
        return None
    return tuple(int(part) for part in value.removeprefix("v").split("."))


def manifest_version(data: bytes, workspace: Callable[[], bytes]) -> str:
    import tomllib
    manifest = tomllib.loads(data.decode("utf-8-sig"))
    value = manifest.get("package", {}).get("version")
    if isinstance(value, dict) and value.get("workspace") is True:
        value = tomllib.loads(workspace().decode("utf-8-sig")).get("workspace", {}).get("package", {}).get("version")
    if not isinstance(value, str) or not value.strip():
        raise ManagerError("Cargo manifest does not declare a package version.")
    return value.strip()


def source_fingerprint(project: Project) -> str:
    digest = hashlib.sha256()
    for path in project.source_files():
        digest.update(path.relative_to(project.root).as_posix().encode("utf-8"))
        digest.update(b"\0" + bytes.fromhex(sha256(path)))
    return digest.hexdigest()


@dataclass(frozen=True)
class LocalOverview:
    source: str
    portable: str
    latest_zip: str
    build_status: str
    next_tag: str


def local_overview(project: Project) -> LocalOverview:
    """Local evidence only: never infer the running game's version from Cargo."""
    known = []
    try:
        source = manifest_version(safe_target(project.root, "app/Cargo.toml").read_bytes(),
                                  lambda: safe_target(project.root, "Cargo.toml").read_bytes())
        number = numeric_version(source)
        if number is not None:
            known.append(number)
    except (OSError, ValueError, ManagerError):
        source = "Unknown"
    portable = []
    for relative, label in ((".oztapm-version", "game folder"),
                            ("release/OZtapM/.oztapm-version", "portable x64"),
                            ("release/win32/OZtapM/.oztapm-version", "portable x86")):
        path = project.root / relative
        try:
            if any(is_link(parent) for parent in (path, *path.parents) if parent.exists() and parent != project.root.parent):
                continue
            if path.stat().st_size > 64:
                continue
            tag = path.read_text(encoding="utf-8-sig").strip()
            number = numeric_version(tag)
            if number is not None:
                portable.append(f"{label}: {tag}")
                known.append(number)
        except (OSError, ValueError):
            pass
    latest = []
    release = project.root / "release"
    if release.is_dir() and not is_link(release):
        candidates = sorted((p for base in (release, release / "win32") if base.is_dir() and not is_link(base)
                             for p in base.glob("OZtapM-win*.zip") if p.is_file() and not is_link(p)),
                            key=lambda p: p.stat().st_mtime_ns, reverse=True)
        seen = set()
        for path in candidates[:100]:
            match = re.fullmatch(r"OZtapM-win(32|64)_.+\.zip", path.name)
            if not match or match[1] in seen:
                continue
            seen.add(match[1])
            label = "x86" if match[1] == "32" else "x64"
            try:
                with zipfile.ZipFile(path) as archive:
                    info = archive.getinfo("OZtapM/.oztapm-version")
                    if info.file_size > 64:
                        raise ValueError("Invalid marker")
                    tag = archive.read(info).decode("utf-8-sig").strip()
                    number = numeric_version(tag)
                    if number is None:
                        raise ValueError("Invalid marker")
                    known.append(number)
                    latest.append(f"{label}: {tag}")
            except (OSError, ValueError, KeyError, RuntimeError, zipfile.BadZipFile):
                latest.append(f"{label}: version unknown (ZIP has no valid marker)")
    build_status = "No recorded build for this source. Existing ZIPs do not prove which source they contain."
    record_path = project.root / ".oztapm-manager/builds.json"
    try:
        if record_path.is_file() and not is_link(record_path.parent) and not is_link(record_path):
            if record_path.stat().st_size > 1024 * 1024:
                raise ValueError("Oversized build record")
            records = json.loads(record_path.read_text(encoding="utf-8"))
            if not isinstance(records, dict):
                raise ValueError("Invalid build record")
            current = source_fingerprint(project)
            parts = []
            for architecture in BUILD_TARGETS:
                record = records.get(architecture, {})
                if not isinstance(record, dict):
                    raise ValueError("Invalid build record")
                if record:
                    same = record.get("fingerprint") == current and record.get("consistent") is True
                    parts.append(f"{architecture}: {record['tag']} — " + ("matches current source" if same else "source changed; rebuild needed"))
            if parts:
                build_status = " | ".join(parts)
    except (OSError, ValueError, KeyError, TypeError):
        build_status = "Build record unavailable; rebuild to record the source version."
    next_tag = ""
    if known:
        major, minor, patch = max(known)
        next_tag = f"v{major}.{minor}.{patch + 1}"
    return LocalOverview(source, " | ".join(portable) or "Unknown (no installed-game version marker)",
                         " | ".join(latest) or "No local release ZIP found", build_status, next_tag)


@dataclass(frozen=True)
class VersionReport:
    repo: str
    branch: str
    checked_at: str
    local: str | None
    remote: str | None
    stable: str | None
    proposed: str
    suggested: str | None
    differences: int
    warnings: tuple[str, ...]
    text: str


def check_versions(project: Project, repo: str, branch: str = "", proposed: str = "",
                   archives: tuple[Path, ...] = (), runner: Runner | None = None) -> VersionReport:
    """Read-only comparison. Never apply files, create tags, or upload content."""
    repo = repository(repo)
    runner = runner or Runner(project.root, project.log)
    preview = preview_source(project, repo, branch, runner, require_write=False)
    warnings = list(preview.skipped)

    def remote_file(name: str) -> bytes:
        # Pin to the same commit used for the source comparison, not a moving branch.
        result = source_api(project, runner, "GET",
                            f"repos/{repo}/contents/{name}?ref={quote(preview.head, safe='')}")
        if result.get("type") != "file" or result.get("encoding") != "base64" or result.get("size", 0) > 1024 * 1024:
            raise ManagerError(f"Unsupported remote manifest: {name}")
        return base64.b64decode(result["content"])

    try:
        local = manifest_version(safe_target(project.root, "app/Cargo.toml").read_bytes(),
                                 lambda: safe_target(project.root, "Cargo.toml").read_bytes())
    except (OSError, ValueError, ManagerError) as error:
        local = None
        warnings.append(f"Local package version unavailable: {error}")
    try:
        remote = manifest_version(remote_file("app/Cargo.toml"), lambda: remote_file("Cargo.toml"))
    except (OSError, ValueError, ManagerError) as error:
        remote = None
        warnings.append(f"GitHub branch package version unavailable: {error}")

    # Paginate all release/tag pages rather than silently comparing just the
    # first page. Drafts still reserve their tag, but aren't stable releases.
    gh = runner.executable("gh")
    def pages(endpoint: str) -> list[dict]:
        result = json.loads(runner.capture([gh, "api", "--method", "GET", endpoint,
                                           "--paginate", "--slurp"], timeout=180))
        if not isinstance(result, list) or any(not isinstance(page, list) for page in result):
            raise ManagerError("Unexpected GitHub pagination response; version check incomplete.")
        return [item for page in result for item in page]

    releases = pages(f"repos/{repo}/releases?per_page=100")
    tags = pages(f"repos/{repo}/tags?per_page=100")
    stable_releases = [release["tag_name"] for release in releases
                       if not release.get("draft") and not release.get("prerelease")
                       and numeric_version(release["tag_name"]) is not None]
    stable = max(stable_releases, key=numeric_version) if stable_releases else None
    reserved = {tag["name"] for tag in tags} | {release["tag_name"] for release in releases}
    reserved_numbers = {number for value in reserved if (number := numeric_version(value)) is not None}
    planned = numeric_version(proposed.strip())
    local_number, remote_number = numeric_version(local or ""), numeric_version(remote or "")
    stable_number = numeric_version(stable or "")
    recommendations = []

    def comparison(label: str, left: tuple | None, right: tuple | None) -> str:
        if left is None or right is None:
            return f"{label}: cannot compare (missing/non-numeric stable version)."
        relation = "older than" if left < right else "newer than" if left > right else "equal to"
        return f"{label}: {relation} GitHub."

    lines = [f"Repository: {repo}", f"Branch: {preview.branch} @ {preview.head}",
             f"Local app/Cargo.toml: {local or 'Unknown'}",
             f"GitHub branch app/Cargo.toml: {remote or 'Unknown'}",
             f"Highest published stable release (numeric): {stable or 'None found'}",
             f"Planned build/release tag: {proposed.strip() or '(not set)'}", "",
             comparison("Local package vs branch", local_number, remote_number),
             comparison("Local package vs published release", local_number, stable_number),
             f"Source check: {len(preview.changes)} eligible local files are new/different against this branch."]
    if preview.changes:
        recommendations.append("Review changes in Upload source to GitHub before publishing. Differences alone cannot tell which code is newer without shared Git history.")
        lines.extend(f"  {change.status}: {change.relative}" for change in preview.changes[:15])
        if len(preview.changes) > 15:
            lines.append(f"  ... and {len(preview.changes) - 15} more (use the source preview).")
    else:
        recommendations.append("Compared eligible local files match the branch. A source upload is not needed for those files.")
    if remote_number is not None and local_number is not None and local_number < remote_number:
        recommendations.append("The local package version is behind the branch. Review/update your local source first; do not blindly overwrite GitHub with an older copy.")
    if stable_number is not None and local_number is not None and local_number < stable_number:
        recommendations.append("A newer game release exists on GitHub. The Cargo version may also be stale: manager builds embed their chosen tag in the ZIP without rewriting Cargo.toml.")
    if stable_number is not None and local_number == stable_number:
        recommendations.append("The local package and released version match. New code for players needs a fresh release tag; equal version numbers do not prove equal code.")
    if stable_number is not None and local_number is not None and local_number > stable_number:
        recommendations.append("The local package version is ahead of the published release. Review/test your code before making a new release.")
    if not stable:
        recommendations.append("No numeric published stable release exists. Drafts, prereleases and non-numeric tags are not treated as released game versions.")

    if planned is None or not re.fullmatch(r"v[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}", proposed.strip()):
        recommendations.append("Choose a planned tag in vMAJOR.MINOR.PATCH form.")
    elif planned in reserved_numbers:
        recommendations.append("The planned version is already reserved by a GitHub tag/release (possibly a draft). For changed code choose a new version; use Add to existing release only for its missing architecture.")
    elif stable_number is not None and planned <= stable_number:
        recommendations.append("The planned version is not newer than the published stable release. Choose a higher version for a game update.")
    elif any(planned < number for number in (local_number, remote_number) if number is not None):
        recommendations.append("The planned version is below a local/branch package version. Review the version choice before publishing.")
    else:
        recommendations.append("The planned version is unused and not behind the known stable/package versions. It can be used for a new release after review/testing; the tag alone does not verify the build.")

    known = [number for number in (local_number, remote_number, planned, *reserved_numbers) if number is not None]
    suggested = None
    if known:
        candidate = max(known)
        if candidate in reserved_numbers:
            major, minor, patch = candidate
            candidate = (major, minor, patch + 1)
        value = "v" + ".".join(map(str, candidate))
        if numeric_version(value) is not None:
            suggested = value
    else:
        suggested = "v0.1.0"
    lines.extend(["", "Selected game ZIP version markers (not used as the source version):"])
    for path in archives:
        try:
            with zipfile.ZipFile(path) as content:
                try:
                    info = content.getinfo("OZtapM/.oztapm-version")
                except KeyError:
                    lines.append(f"  {path.name}: no marker; upload stamps a copy with the chosen version.")
                    continue
                if info.file_size > 64:
                    raise ManagerError("Oversized version marker")
                marker = content.read(info).decode("utf-8-sig").strip()
                if numeric_version(marker) is None:
                    raise ManagerError("Invalid version marker")
                lines.append(f"  {path.name}: {marker}")
                if numeric_version(marker) != planned:
                    warnings.append(f"{path.name}: ZIP marker {marker} differs from the planned tag. Rebuild or choose the matching version before uploading.")
        except (OSError, ValueError, RuntimeError, zipfile.BadZipFile, ManagerError) as error:
            warnings.append(f"Cannot check ZIP {path.name}: {error}")
    if not archives:
        lines.append("  No ZIP selected.")
    lines.extend(["", "Recommendations:", *("- " + value for value in recommendations),
                  f"- Suggested unused tag: {suggested or 'choose manually'} (optional patch-level suggestion, not a release decision).",
                  "", "Scope: eligible local source only; remote-only files, staged updates, media packs and local EXEs are not compared.",
                  "Version numbers are hints, not proof of freshness. No download/apply/upload/version rewrite has been performed."])
    if warnings:
        lines.extend(["", "Warnings / incomplete checks:", *("- " + value for value in warnings)])
    checked_at = time.strftime("%Y-%m-%d %H:%M:%S")
    lines.insert(2, f"Checked at: {checked_at} (snapshot; recheck before publishing)")
    return VersionReport(repo, preview.branch, checked_at, local, remote, stable, proposed.strip(),
                         suggested, len(preview.changes), tuple(warnings), "\n".join(lines))


def repository(value: str) -> str:
    value = value.strip().removeprefix("https://github.com/").rstrip("/").removesuffix(".git")
    if not re.fullmatch(r"[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+", value) or value.endswith("/.") or value.endswith("/.."):
        raise ManagerError("Use owner/repository, for example threeveezero/OZtapM-Rust.")
    return value


def build_release(project: Project, tag: str, runner: Runner | None = None,
                  *, architecture: str = "win64") -> Path:
    tag = version_tag(tag)
    if architecture not in BUILD_TARGETS:
        raise ManagerError("Choose win32 (x86) or win64 (x64) for the Windows game build.")
    triple, label, requirement, machine = BUILD_TARGETS[architecture]
    if os.name != "nt":
        raise ManagerError("The Windows release build must run on Windows with the MSVC Rust toolchain.")
    if architecture == "win32":
        script = safe_target(project.root, "app/build.rs")
        if script.is_file():
            content = script.read_text(encoding="utf-8-sig")
            if "windres" in content and not ("pe-i386" in content and "CARGO_CFG_TARGET_ARCH" in content):
                raise ManagerError("32-bit build needs the architecture-aware icon fix in app/build.rs. "
                                   "Obtain the Rust build.rs fix, place it in updates/, review then Apply. "
                                   "No source files were changed by this build request.")
    runner = runner or Runner(project.root, project.log)
    cargo, rustup = runner.executable("cargo"), runner.executable("rustup")
    project.log(f"Building the {label} Windows game: {triple}. ZIPs for other architectures are kept.")
    project.source_backup()
    fingerprint = source_fingerprint(project)
    installed = runner.capture([rustup, "target", "list", "--installed"])
    if triple not in installed.splitlines():
        runner.stream([rustup, "target", "add", triple])
    env = os.environ.copy()
    env["RUSTFLAGS"] = (env.get("RUSTFLAGS", "") + " -C target-feature=+crt-static").strip()
    # Encoded flags take precedence over RUSTFLAGS in Cargo.
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        env["CARGO_ENCODED_RUSTFLAGS"] += "\x1f-C\x1ftarget-feature=+crt-static"
    runner.stream([cargo, "rustc", "-p", "oztapm-app", "--bin", "oztapm", "--release", "--locked",
                   "--target", triple, "--target-dir", str(project.root / "target"),
                   "--", "-C", "link-arg=/SUBSYSTEM:WINDOWS", "-C", "link-arg=/ENTRY:mainCRTStartup"], env=env)
    executable = project.root / "target" / triple / "release/oztapm.exe"
    if not executable.is_file():
        raise ManagerError("Cargo did not produce the expected Windows executable.")
    # Never label a stale/wrong-machine EXE as the selected architecture.
    with executable.open("rb") as content:
        header = content.read(64)
        if len(header) != 64 or header[:2] != b"MZ":
            raise ManagerError("Cargo output is not a valid Windows PE executable.")
        offset = int.from_bytes(header[60:64], "little")
        if offset < 64 or offset > executable.stat().st_size - 6:
            raise ManagerError("Cargo output has an invalid Windows PE header.")
        content.seek(offset)
        pe = content.read(6)
        if pe[:4] != b"PE\0\0" or int.from_bytes(pe[4:6], "little") != machine:
            raise ManagerError(f"Cargo output does not match the selected {label} architecture. Nothing packaged.")
    media = []
    for name in ("assets", "skins"):
        folder = project.root / name
        if not folder.is_dir():
            folder = project.root / "dist/win-x64" / name
        if not folder.is_dir():
            raise ManagerError(f"Missing bundled {name} folder.")
        for path in walk_files(folder):
            if path.name in {"stage3-01.osu", "delete.mp3"} or path.name.endswith("~") or ".hashi-" in path.name:
                continue
            media.append((path, "OZtapM/" + name + "/" + path.relative_to(folder).as_posix()))
    folder = private_folder(project.root, "release")
    archive_path = folder / f"OZtapM-{architecture}_{tag}_{stamp()}.zip"
    partial = archive_path.with_suffix(".zip.partial")
    project.log("Packing the Windows ZIP. Already-compressed music/images are stored without recompression.")
    try:
        with zipfile.ZipFile(partial, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
            archive.write(executable, "OZtapM/oztapm.exe")
            for path, name in media:
                compression = zipfile.ZIP_STORED if path.suffix.lower() in {".mp3", ".ogg", ".flac", ".png", ".jpg", ".jpeg", ".zip", ".osz"} else zipfile.ZIP_DEFLATED
                archive.write(path, name, compress_type=compression)
            archive.writestr("OZtapM/.oztapm-version", tag)
            readme = f"Extract the whole ZIP and run oztapm.exe beside assets and skins.\n{label} game. Requires {requirement}.\n"
            if architecture == "win32":
                readme += "Update this x86 build manually; the current in-game updater selects x64 assets.\n"
            archive.writestr("OZtapM/README.txt", readme)
        validate_release(partial, tag)
        os.replace(partial, archive_path)
    except Exception:
        partial.unlink(missing_ok=True)
        raise
    project.log(f"Ready: {archive_path}")
    try:
        record_path = private_folder(project.root, ".oztapm-manager") / "builds.json"
        records = json.loads(record_path.read_text(encoding="utf-8")) if record_path.is_file() else {}
        records[architecture] = {"tag": tag, "archive": archive_path.name, "fingerprint": fingerprint,
                                 "consistent": source_fingerprint(project) == fingerprint,
                                 "built_at": time.strftime("%Y-%m-%d %H:%M:%S")}
        json_file(record_path, records)
    except Exception as error:
        project.log(f"ZIP is ready, but its local build record could not be saved: {error}")
    return archive_path


def validate_release(path: Path, tag: str, *, require_marker: bool = True) -> None:
    version_tag(tag)
    with zipfile.ZipFile(path) as archive:
        names = set()
        total = 0
        for info in archive.infolist():
            name = relative_name(info.filename)
            if name.casefold() in names:
                raise ManagerError("Duplicate paths in release ZIP.")
            names.add(name.casefold())
            if stat.S_IFMT(info.external_attr >> 16) == stat.S_IFLNK:
                raise ManagerError("Links are not allowed in release ZIPs.")
            if not (name in {"OZtapM", "OZtapM/oztapm.exe", "OZtapM/README.txt", "OZtapM/.oztapm-version", "OZtapM/assets", "OZtapM/skins"}
                    or name.startswith(("OZtapM/assets/", "OZtapM/skins/"))):
                raise ManagerError(f"Unexpected release file: {name}. Only packaged game files may be uploaded.")
            total += info.file_size
            if total > 8 * 1024**3 or len(names) > 100000:
                raise ManagerError("Release ZIP exceeds the supported size.")
        required = {"oztapm/oztapm.exe"}
        if require_marker:
            required.add("oztapm/.oztapm-version")
        if not required.issubset(names) or not any(n.startswith("oztapm/assets/") for n in names) or not any(n.startswith("oztapm/skins/") for n in names):
            raise ManagerError("ZIP must contain OZtapM/oztapm.exe, assets, skins and .oztapm-version. Build it with this manager first.")
        if "oztapm/.oztapm-version" in names:
            marker = archive.getinfo("OZtapM/.oztapm-version")
            if marker.file_size > 64 or archive.read(marker).decode("utf-8-sig").strip() != tag:
                raise ManagerError("ZIP version differs from the version field. Rebuild with the chosen version.")
        with archive.open("OZtapM/oztapm.exe") as executable:
            if executable.read(2) != b"MZ":
                raise ManagerError("Not a Windows executable.")


def github_status(project: Project, repo: str, runner: Runner | None = None) -> dict:
    repo = repository(repo)
    runner = runner or Runner(project.root, project.log)
    gh = runner.executable("gh")
    try:
        account = runner.capture([gh, "api", "user", "--jq", ".login"])
        data = json.loads(runner.capture([gh, "repo", "view", repo, "--json", "nameWithOwner,visibility,viewerPermission,url"]))
    except ManagerError as error:
        raise ManagerError(f"GitHub access failed. Sign in in a terminal with: gh auth login\n{error}") from error
    data["account"] = account
    return data


def upload_architecture(archive: Path) -> str:
    match = re.fullmatch(r"OZtapM-win(32|64)_.+\.zip", archive.name)
    if not match:
        raise ManagerError("Upload requires an asset named OZtapM-win32_*.zip or OZtapM-win64_*.zip.")
    if "#" in str(archive):
        raise ManagerError("Choose a ZIP path without # (GitHub CLI treats # as an asset label).")
    return match[1]


def prepare_upload(project: Project, archive: Path, tag: str) -> Path:
    """BAT builds lack the marker: stamp a COPY, without recompressing media."""
    validate_release(archive, tag, require_marker=False)
    with zipfile.ZipFile(archive) as content:
        if "OZtapM/.oztapm-version" in content.namelist():
            return archive
    architecture = upload_architecture(archive)
    target = private_folder(project.root, "release") / f"OZtapM-win{architecture}_{tag}_{stamp()}.zip"
    try:
        shutil.copyfile(archive, target)
        with zipfile.ZipFile(target, "a") as content:
            content.writestr("OZtapM/.oztapm-version", tag)
        validate_release(target, tag)
    except Exception:
        target.unlink(missing_ok=True)
        raise
    project.log(f"Added version marker to a copy (original unchanged): {target}")
    return target


def publish_release(project: Project, repo: str, tag: str, title: str, archive: Path | list[Path],
                    runner: Runner | None = None, *, attach: bool = False) -> str:
    repo, tag = repository(repo), version_tag(tag)
    archives = [Path(path).resolve() for path in (archive if isinstance(archive, list) else [archive])]
    if not archives or len(archives) > 2:
        raise ManagerError("Choose one Windows ZIP, or one ZIP for each architecture.")
    architectures = [upload_architecture(path) for path in archives]
    if len(set(architectures)) != len(architectures):
        raise ManagerError("Choose at most one ZIP per architecture.")
    label = " + ".join(f"x{('86' if arch == '32' else '64')}" for arch in sorted(architectures))
    title = title.strip() or f"OZtapM {tag} - Windows {label}"
    if len(title) > 200 or any(ord(char) < 32 for char in title):
        raise ManagerError("Release title must be one line, at most 200 characters.")
    for path in archives:
        validate_release(path, tag, require_marker=False)
    runner = runner or Runner(project.root, project.log)
    status = github_status(project, repo, runner)
    if status["viewerPermission"] not in {"ADMIN", "MAINTAIN", "WRITE"}:
        raise ManagerError("Your GitHub account does not have write access to this repository.")
    gh = runner.executable("gh")
    url = f"https://github.com/{repo}/releases/tag/{tag}"
    if attach:
        existing = json.loads(runner.capture([gh, "release", "view", tag, "--repo", repo, "--json", "assets,isDraft"]))
        for asset in existing["assets"]:
            if any(asset["name"].startswith(f"OZtapM-win{arch}_") for arch in architectures):
                raise ManagerError("That architecture already has an asset on this release. Nothing overwritten.")
        ready = [prepare_upload(project, path, tag) for path in archives]
        # No --clobber: never replace another publisher's files, including races.
        runner.stream([gh, "release", "upload", tag, *map(str, ready), "--repo", repo])
        project.log(f"Attached ZIP(s) to {url}; release visibility/latest status unchanged.")
        return url
    releases = json.loads(runner.capture([gh, "release", "list", "--repo", repo, "--limit", "100", "--json", "tagName"]))
    if any(release["tagName"] == tag for release in releases):
        raise ManagerError(f"Release {tag} already exists. Choose 'Add to existing release' to attach the other architecture, or use a new version.")
    ready = [prepare_upload(project, path, tag) for path in archives]
    notes = (f"Windows {label} portable release. Extract each ZIP separately and run OZtapM/oztapm.exe. "
             "Keep assets and skins beside the executable. x86 targets Windows 10; x64 targets 64-bit Windows 10/11. "
             "The current in-game updater selects x64 assets; update the x86 game manually.")
    # A concurrent creator or an older existing tag is still protected by
    # gh release create failing. Never use --clobber or delete a remote release.
    runner.stream([gh, "release", "create", tag, "--repo", repo, "--draft", "--title", title, "--notes", notes])
    try:
        runner.stream([gh, "release", "upload", tag, *map(str, ready), "--repo", repo])
        latest = "--latest" if "64" in architectures else "--latest=false"
        runner.stream([gh, "release", "edit", tag, "--repo", repo, "--draft=false", latest])
    except Exception as error:
        raise ManagerError(f"Publication did not finish. A draft may remain; inspect it before retrying:\n{url}\n{error}") from error
    project.log(f"Published {url}")
    return url
