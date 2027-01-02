"""Offline fixtures; never apply to the real project or upload to GitHub.

Run: py -3 -B -m unittest discover -s manager/tests -p test_oztap_manager.py -v
"""
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

UPDATES = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(UPDATES))
import oztap_manager_core as core


def write(root, name, content):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content.encode() if isinstance(content, str) else content)
    return path


def release_zip(path, tag="v0.1.1", extra=None):
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("OZtapM/oztapm.exe", b"MZfixture")
        archive.writestr("OZtapM/.oztapm-version", tag)
        archive.writestr("OZtapM/assets/maps/chart.osu", "fixture")
        archive.writestr("OZtapM/skins/default/skin.ini", "fixture")
        for name, data in (extra or {}).items():
            archive.writestr(name, data)
    return path


def pe_fixture(machine):
    header = bytearray(64)
    header[:2] = b"MZ"
    header[60:64] = (64).to_bytes(4, "little")
    return bytes(header) + b"PE\0\0" + machine.to_bytes(2, "little") + b"fixture"


class FakeRunner:
    def __init__(self, root, fail=None, existing=False, assets=None, installed=None, output=None):
        self.root = root
        self.fail = fail
        self.existing = existing
        self.calls = []
        self.assets = assets or []
        self.installed = core.TRIPLE if installed is None else installed
        self.output = output

    @staticmethod
    def executable(name):
        return name

    def capture(self, command, timeout=90):
        self.calls.append(command)
        if command[:3] == ["rustup", "target", "list"]:
            return self.installed
        if command[:3] == ["gh", "api", "user"]:
            return "fixture-user"
        if command[:3] == ["gh", "repo", "view"]:
            return json.dumps({"viewerPermission": "ADMIN", "visibility": "PUBLIC", "nameWithOwner": core.DEFAULT_REPO})
        if command[:3] == ["gh", "release", "list"]:
            return json.dumps([{"tagName": "v0.1.1"}] if self.existing else [])
        if command[:3] == ["gh", "release", "view"]:
            return json.dumps({"assets": [{"name": name} for name in self.assets], "isDraft": False})
        raise AssertionError(f"Unexpected mocked command: {command}")

    def stream(self, command, env=None):
        self.calls.append(command)
        if self.fail and self.fail in command:
            raise core.ManagerError("Injected command failure")
        if command[0] == "cargo":
            assert "+crt-static" in env["RUSTFLAGS"]
            triple = command[command.index("--target") + 1]
            machine = 0x014C if triple == "i686-pc-windows-msvc" else 0x8664
            write(self.root, f"target/{triple}/release/oztapm.exe", self.output if self.output is not None else pe_fixture(machine))


class SourceRunner(FakeRunner):
    """In-memory GitHub Git Database API. No network/Git changes."""
    def __init__(self, root, remote=None, move_at=None, reject_update=False):
        super().__init__(root)
        self.remote = remote or []
        self.api_calls = []
        self.head_reads = 0
        self.move_at = move_at
        self.reject_update = reject_update

    def capture(self, command, timeout=90):
        if command[:3] != ["gh", "api", "--method"]:
            return super().capture(command, timeout)
        method, endpoint = command[3:5]
        payload = json.loads(Path(command[-1]).read_text()) if "--input" in command else None
        self.api_calls.append((method, endpoint, payload))
        if method == "GET":
            if "/git/ref/heads/" in endpoint:
                self.head_reads += 1
                head = "other-head" if self.move_at and self.head_reads >= self.move_at else "old-head"
                return json.dumps({"object": {"sha": head}})
            if "/git/commits/" in endpoint:
                return json.dumps({"tree": {"sha": "old-tree"}})
            if "/git/trees/" in endpoint:
                return json.dumps({"tree": self.remote, "truncated": False})
            return json.dumps({"default_branch": "main"})
        if endpoint.endswith("/git/blobs"):
            import base64
            return json.dumps({"sha": core.git_blob(base64.b64decode(payload["content"]))})
        if endpoint.endswith("/git/trees"):
            return json.dumps({"sha": "new-tree"})
        if endpoint.endswith("/git/commits"):
            return json.dumps({"sha": "new-commit"})
        if method == "PATCH":
            if self.reject_update:
                raise core.ManagerError("Protected branch")
            return json.dumps({"object": {"sha": "new-commit"}})
        raise AssertionError(command)


class VersionRunner(SourceRunner):
    def __init__(self, root, *, remote_version="0.1.0", releases=None, tags=None,
                 remote=None, read_only=False, manifests=None):
        super().__init__(root, remote=remote)
        self.releases = releases if releases is not None else [[{"tag_name": "v0.1.0", "draft": False, "prerelease": False}]]
        self.tags = tags if tags is not None else [[{"name": "v0.1.0"}]]
        self.read_only = read_only
        self.manifests = manifests if manifests is not None else {
            "app/Cargo.toml": f'[package]\nname="oztapm-app"\nversion="{remote_version}"\n'.encode()
        }

    def capture(self, command, timeout=90):
        if command[:3] == ["gh", "repo", "view"] and self.read_only:
            return json.dumps({"viewerPermission": "READ", "visibility": "PUBLIC", "nameWithOwner": core.DEFAULT_REPO})
        if command[:3] == ["gh", "api", "--method"]:
            endpoint = command[4]
            if "/contents/" in endpoint:
                import base64
                self.api_calls.append((command[3], endpoint, None))
                name = endpoint.split("/contents/", 1)[1].split("?", 1)[0]
                if name not in self.manifests:
                    raise core.ManagerError("Manifest not found")
                data = self.manifests[name]
                return json.dumps({"type": "file", "size": len(data), "encoding": "base64",
                                   "content": base64.b64encode(data).decode("ascii")})
            if endpoint.endswith(("/releases?per_page=100", "/tags?per_page=100")):
                self.api_calls.append((command[3], endpoint, None))
                assert "--paginate" in command and "--slurp" in command
                return json.dumps(self.releases if "/releases?" in endpoint else self.tags)
        return super().capture(command, timeout)


class ManagerTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix=".manager-test-", dir=Path(__file__).parent)
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name)
        self.root = self.base / "project with spaces"
        write(self.root, "Cargo.toml", '[workspace]\nmembers=["app"]\n')
        write(self.root, "Cargo.lock", "fixture lock")
        write(self.root, "app/Cargo.toml", '[package]\nname="oztapm-app"\nversion="0.1.0"\n')
        write(self.root, "app/src/main.rs", "old main\n")
        write(self.root, "src/lib.rs", "old engine\n")
        write(self.root, "app/assets/font.ttf", b"font")
        self.project = core.Project(self.root, lambda _: None)

    def import_file(self, name="main.rs", text="new main\n"):
        return self.project.ingest([write(self.base / "drop", name, text)])

    def test_import_only_stages_and_detects_modified(self):
        items = self.import_file()
        self.assertEqual(items[0].relative, "app/src/main.rs")
        self.assertEqual(items[0].status, "Modified")
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")
        self.assertTrue(items[0].source.is_relative_to(self.root / ".oztapm-manager"))

    def test_same_file_is_not_selected(self):
        item = self.import_file(text="old main\n")[0]
        self.assertEqual(item.status, "Same")
        self.assertFalse(item.selected)
        with self.assertRaises(core.ManagerError):
            self.project.apply([item])

    def test_engine_flat_routing(self):
        self.assertEqual(self.import_file("lib.rs")[0].relative, "src/lib.rs")
        self.assertEqual(self.import_file("mania_new.rs")[0].relative, "src/mania_new.rs")
        self.assertEqual(self.import_file("updater.rs")[0].relative, "app/src/updater.rs")

    def test_flat_manifest_content_routing(self):
        self.assertEqual(self.import_file("Cargo.toml", '[workspace]\nmembers=[]')[0].relative, "Cargo.toml")
        self.assertEqual(self.import_file("Cargo.toml", '[package]\nname="oztapm-app"')[0].relative, "app/Cargo.toml")
        with self.assertRaises(core.ManagerError):
            self.import_file("Cargo.toml", '[package]\nname="other"')

    def test_explicit_app_src_folder_keeps_destination(self):
        path = write(self.base, "drop/app/src/nested/mod.rs", "nested")
        item = self.project.ingest([path.parent.parent])[0]
        self.assertEqual(item.relative, "app/src/nested/mod.rs")

    def test_folder_import_skips_old_updates_and_build_output(self):
        folder = self.base / "updates"
        write(folder, "main.rs", "new")
        write(folder, "applied_yesterday/main.rs", "old")
        write(folder, "target/main.rs", "old")
        write(folder, ".manager/main.rs", "old")
        self.assertEqual(len(self.project.ingest([folder])), 1)

    def test_apply_and_restore_overwritten_and_new_files(self):
        write(self.root, "OZtap DATA/Profiles/sentinel", "private")
        items = self.import_file() + self.import_file("new.rs", "new file")
        backup = self.project.apply(items)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "new main\n")
        self.assertEqual((backup / "files/app/src/main.rs").read_text(), "old main\n")
        self.project.restore(backup)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")
        self.assertFalse((self.root / "app/src/new.rs").exists())
        self.assertEqual((self.root / "OZtap DATA/Profiles/sentinel").read_text(), "private")

    def test_changed_current_file_blocks_apply(self):
        items = self.import_file()
        write(self.root, "app/src/main.rs", "user edit")
        with self.assertRaisesRegex(core.ManagerError, "since comparison"):
            self.project.apply(items)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "user edit")

    def test_altered_staged_file_blocks_apply(self):
        items = self.import_file()
        items[0].source.write_text("unexpected")
        with self.assertRaisesRegex(core.ManagerError, "Staged file changed"):
            self.project.apply(items)

    def test_apply_rolls_back_after_copy_failure(self):
        items = self.import_file() + self.import_file("new.rs", "new file")
        copy = core.atomic_copy

        def injected(source, destination):
            if source == items[1].source:
                raise OSError("Injected write failure")
            copy(source, destination)

        with patch.object(core, "atomic_copy", side_effect=injected):
            with self.assertRaisesRegex(core.ManagerError, "previous files restored"):
                self.project.apply(items)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")
        self.assertFalse((self.root / "app/src/new.rs").exists())

    def test_restore_refuses_newer_work_before_any_writes(self):
        backup = self.project.apply(self.import_file() + self.import_file("new.rs", "new file"))
        write(self.root, "app/src/new.rs", "newer work")
        with self.assertRaisesRegex(core.ManagerError, "newer work"):
            self.project.restore(backup)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "new main\n")
        self.assertEqual((self.root / "app/src/new.rs").read_text(), "newer work")

    def test_recheck_adopts_latest_current_version(self):
        items = self.import_file()
        write(self.root, "app/src/main.rs", "user edit")
        self.project.refresh(items[0])
        backup = self.project.apply(items)
        self.assertEqual((backup / "files/app/src/main.rs").read_text(), "user edit")

    def test_destination_edit_is_validated(self):
        item = self.import_file()[0]
        self.project.refresh(item, "src/other.rs")
        self.assertEqual(item.status, "New")
        with self.assertRaises(core.ManagerError):
            self.project.refresh(item, "../escape.rs")

    def test_duplicate_destinations_rejected(self):
        first = write(self.base / "a", "main.rs", "a")
        second = write(self.base / "b", "main.rs", "b")
        with self.assertRaisesRegex(core.ManagerError, "same destination"):
            self.project.ingest([first, second])

    def test_unsafe_and_private_destinations_rejected(self):
        for name in ("../bad.rs", "C:/bad.rs", "/bad.rs", "app/src/NUL.rs", "app/src/x:ads",
                     "app/src/a./b.rs", ".git/config", "backups/x.rs", "OZtap DATA/Profiles/records",
                     "app/src/../main.rs", "app/src//file.rs"):
            with self.subTest(name=name), self.assertRaises(core.ManagerError):
                core.allowed_destination(name)

    def test_update_zip_preserves_explicit_layout(self):
        path = self.base / "source.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("app/src/main.rs", "new")
            archive.writestr("src/lib.rs", "engine")
        self.assertEqual({i.relative for i in self.project.ingest([path])}, {"app/src/main.rs", "src/lib.rs"})

    def test_zip_traversal_and_links_rejected(self):
        path = self.base / "bad.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("../escape.rs", "bad")
        with self.assertRaises(core.ManagerError):
            self.project.ingest([path])
        with zipfile.ZipFile(path, "w") as archive:
            info = zipfile.ZipInfo("app/src/link.rs")
            info.create_system = 3
            info.external_attr = (stat.S_IFLNK | 0o777) << 16
            archive.writestr(info, "../secret")
        with self.assertRaisesRegex(core.ManagerError, "links"):
            self.project.ingest([path])

    def test_source_backup_excludes_unrelated_files(self):
        for name in ("unrelated.3ds", "project.zip", "target/output.exe", "updates/old/main.rs",
                     "assets/maps/song.mp3", "skins/default/skin.ini", "OZtap DATA/Profiles/record"):
            write(self.root, name, "not a source backup")
        backup = self.project.source_backup()
        with zipfile.ZipFile(backup) as archive:
            names = archive.namelist()
        self.assertIn("app/src/main.rs", names)
        self.assertIn("app/assets/font.ttf", names)
        self.assertIn("Cargo.toml", names)
        self.assertFalse(any(n.startswith(("assets/", "skins/", "updates/", "target/", "OZtap DATA/")) for n in names))

    def test_linked_destination_parent_is_rejected(self):
        real_is_link = core.is_link
        with patch.object(core, "is_link", side_effect=lambda p: p == self.root / "app/src" or real_is_link(p)):
            with self.assertRaisesRegex(core.ManagerError, "linked/junction destination"):
                self.import_file()
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")

    def test_linked_staging_folder_is_rejected(self):
        (self.root / ".oztapm-manager").mkdir()
        real_is_link = core.is_link
        with patch.object(core, "is_link", side_effect=lambda p: p == self.root / ".oztapm-manager" or real_is_link(p)):
            with self.assertRaisesRegex(core.ManagerError, "Manager folder is linked"):
                self.import_file()

    def test_rust_only_import_excludes_tools_assets_and_manifests(self):
        folder = self.base / "changes"
        for name in ("main.rs", "app/src/nested/helper.rs", "build.rs", "readme.txt", "Cargo.toml", "evil.py", "assets.png", "launch.bat"):
            write(folder, name, "fixture")
        items = self.project.ingest([folder], rust_only=True)
        self.assertEqual({i.relative for i in items}, {"app/src/main.rs", "app/src/nested/helper.rs", "app/build.rs"})
        self.assertFalse((self.root / "updates").exists())
        self.assertTrue(all(i.source.is_relative_to(self.root / ".oztapm-manager") for i in items))

    def test_rust_only_rejects_nonrust_selection(self):
        with self.assertRaisesRegex(core.ManagerError, "No Rust"):
            self.project.ingest([write(self.base, "bad.py", "not rust")], rust_only=True)

    def test_inbox_distinguishes_pending_identical_and_unrelated_files(self):
        modified = write(self.root, "updates/main.rs", "new main")
        same = write(self.root, "updates/src/lib.rs", "old engine\n")
        write(self.root, "updates/notes.txt", "ignore")
        changed, identical = self.project.inbox_status()
        self.assertEqual(changed, [modified])
        self.assertEqual(identical, [same])
        self.assertEqual(modified.read_text(), "new main")

    def test_apply_archives_matching_inbox_and_empties_it_with_restore_working(self):
        source = write(self.root, "updates/main.rs", "new main")
        items = self.project.ingest([source], rust_only=True)
        backup = self.project.apply(items)
        self.assertEqual(list((self.root / "updates").iterdir()), [])
        archived = list((self.root / "backups/update-history").glob("applied-*/main.rs"))
        self.assertEqual(len(archived), 1)
        self.assertEqual(archived[0].read_text(), "new main")
        self.project.restore(backup)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")

    def test_apply_keeps_unselected_inbox_and_external_originals(self):
        source = write(self.root, "updates/main.rs", "new main")
        other = write(self.root, "updates/new.rs", "not selected")
        external = write(self.base, "other.rs", "external original")
        items = self.project.ingest([source, other, external], rust_only=True)
        next(i for i in items if i.relative == "app/src/new.rs").selected = False
        self.project.apply(items)
        self.assertFalse(source.exists())
        self.assertEqual(other.read_text(), "not selected")
        self.assertEqual(external.read_text(), "external original")

    def test_apply_does_not_archive_newly_edited_inbox_file(self):
        source = write(self.root, "updates/main.rs", "snapshot")
        items = self.project.ingest([source], rust_only=True)
        source.write_text("newer pending changes")
        self.project.apply(items)
        self.assertEqual(source.read_text(), "newer pending changes")
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "snapshot")

    def test_inbox_nested_routes_preserved_and_empty_directories_cleaned(self):
        source = write(self.root, "updates/app/src/nested/helper.rs", "helper")
        item, = self.project.ingest([source], rust_only=True)
        self.assertEqual(item.relative, "app/src/nested/helper.rs")
        self.project.apply([item])
        self.assertEqual(list((self.root / "updates").iterdir()), [])

    def test_archive_identical_only_keeps_pending_changes_and_active_source(self):
        same = write(self.root, "updates/main.rs", "old main\n")
        pending = write(self.root, "updates/lib.rs", "changed engine")
        self.assertEqual(self.project.archive_already_applied(), 1)
        self.assertFalse(same.exists())
        self.assertEqual(pending.read_text(), "changed engine")
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")

    def test_linked_inbox_is_rejected(self):
        (self.root / "updates").mkdir()
        real_is_link = core.is_link
        with patch.object(core, "is_link", side_effect=lambda p: p == self.root / "updates" or real_is_link(p)):
            with self.assertRaisesRegex(core.ManagerError, "inbox is linked"):
                self.project.inbox_status()

    def test_archive_failure_does_not_turn_successful_apply_into_failure(self):
        source = write(self.root, "updates/main.rs", "new main")
        items = self.project.ingest([source], rust_only=True)
        real_copy = core.atomic_copy
        def fail_archive(src, dst):
            if "update-history" in dst.parts:
                raise OSError("archive unavailable")
            return real_copy(src, dst)
        with patch.object(core, "atomic_copy", side_effect=fail_archive):
            backup = self.project.apply(items)
        self.assertTrue(backup.is_dir())
        self.assertTrue(source.exists())
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "new main")

    def test_failed_apply_leaves_inbox_untouched(self):
        source = write(self.root, "updates/main.rs", "new main")
        items = self.project.ingest([source], rust_only=True)
        write(self.root, "app/src/main.rs", "edited elsewhere")
        with self.assertRaises(core.ManagerError):
            self.project.apply(items)
        self.assertEqual(source.read_text(), "new main")

    def test_local_overview_does_not_confuse_cargo_and_zip_or_claim_installed_version(self):
        (self.root / "release").mkdir(exist_ok=True)
        release_zip(self.root / "release/OZtapM-win64_v1.0.3_test.zip", "v1.0.3")
        overview = core.local_overview(self.project)
        self.assertEqual(overview.source, "0.1.0")
        self.assertEqual(overview.latest_zip, "x64: v1.0.3")
        self.assertIn("Unknown", overview.portable)
        self.assertIn("No recorded build", overview.build_status)
        self.assertEqual(overview.next_tag, "v1.0.4")

    def test_local_overview_reads_portable_and_x86_bat_zip_markers(self):
        write(self.root, "release/OZtapM/.oztapm-version", "v2.0.0")
        (self.root / "release/win32").mkdir()
        release_zip(self.root / "release/win32/OZtapM-win32_fixture.zip", "v2.0.1")
        overview = core.local_overview(self.project)
        self.assertEqual(overview.portable, "portable x64: v2.0.0")
        self.assertEqual(overview.latest_zip, "x86: v2.0.1")
        self.assertEqual(overview.next_tag, "v2.0.2")

    def test_local_overview_marks_corrupt_or_markerless_zip_unknown_not_filename_version(self):
        path = write(self.root, "release/OZtapM-win64_v9.9.9.zip", "bad zip")
        overview = core.local_overview(self.project)
        self.assertIn("version unknown", overview.latest_zip)
        self.assertEqual(overview.next_tag, "v0.1.1")
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("OZtapM/.oztapm-version", "x" * 65)
        self.assertIn("version unknown", core.local_overview(self.project).latest_zip)

    def test_build_evidence_changes_after_edit_and_returns_after_restore(self):
        self.build_media()
        archive = core.build_release(self.project, "v1.0.3", FakeRunner(self.root))
        self.assertTrue(archive.exists())
        self.assertIn("v1.0.3 — matches current source", core.local_overview(self.project).build_status)
        backup = self.project.apply(self.import_file())
        self.assertIn("source changed; rebuild needed", core.local_overview(self.project).build_status)
        self.project.restore(backup)
        self.assertIn("matches current source", core.local_overview(self.project).build_status)

    def test_local_overview_handles_bad_build_record(self):
        for value in ("broken json", "[]", '{"win32": []}', '{"win64": {"bad": "record"}}'):
            write(self.root, ".oztapm-manager/builds.json", value)
            self.assertIn("unavailable", core.local_overview(self.project).build_status)

    def test_opening_overview_and_empty_inbox_never_writes_to_project(self):
        before = set(self.root.rglob("*"))
        core.local_overview(self.project)
        self.assertEqual(self.project.inbox_status(), ([], []))
        self.assertEqual(set(self.root.rglob("*")), before)

    def test_altered_backup_is_rejected(self):
        backup = self.project.apply(self.import_file())
        (backup / "files/app/src/main.rs").write_text("not the original")
        with self.assertRaisesRegex(core.ManagerError, "altered backup"):
            self.project.restore(backup)
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "new main\n")

    def test_release_validates_version_and_contents(self):
        path = release_zip(self.base / "valid.zip")
        core.validate_release(path, "v0.1.1")
        with self.assertRaisesRegex(core.ManagerError, "differs"):
            core.validate_release(path, "v0.1.2")
        release_zip(path, extra={"OZtapM/OZtap DATA/Profiles/record": "private"})
        with self.assertRaisesRegex(core.ManagerError, "Unexpected release file"):
            core.validate_release(path, "v0.1.1")

    def test_version_and_repository_validation(self):
        self.assertEqual(core.version_tag("v1.2.3"), "v1.2.3")
        self.assertEqual(core.repository("https://github.com/threeveezero/OZtapM-Rust"), core.DEFAULT_REPO)
        for value in ("1.2.3", "v1.2", "v1.2.3-beta", "v1.2.3 & command"):
            with self.assertRaises(core.ManagerError):
                core.version_tag(value)
        with self.assertRaises(core.ManagerError):
            core.repository("owner/repo --delete")

    def test_publish_creates_draft_uploads_then_publishes(self):
        path = release_zip(self.base / "OZtapM-win64_fixture.zip")
        runner = FakeRunner(self.root)
        url = core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "My version", path, runner)
        self.assertTrue(url.endswith("/v0.1.1"))
        changes = [c for c in runner.calls if c[:2] == ["gh", "release"] and c[2] != "list"]
        self.assertEqual([c[2] for c in changes], ["create", "upload", "edit"])
        self.assertIn("--draft", changes[0])
        self.assertIn("--draft=false", changes[2])
        self.assertFalse(any("push" in c or "--clobber" in c for c in runner.calls))

    def test_publish_existing_release_is_not_overwritten(self):
        path = release_zip(self.base / "OZtapM-win64_fixture.zip")
        runner = FakeRunner(self.root, existing=True)
        with self.assertRaisesRegex(core.ManagerError, "already exists"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", path, runner)
        self.assertFalse(any("create" in c for c in runner.calls))

    def test_publish_rejects_asset_name_incompatible_with_game_updater(self):
        path = release_zip(self.base / "wrong-name.zip")
        runner = FakeRunner(self.root)
        with self.assertRaisesRegex(core.ManagerError, "requires an asset named"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", path, runner)
        self.assertFalse(runner.calls)

    def test_upload_failure_leaves_draft_not_public(self):
        path = release_zip(self.base / "OZtapM-win64_fixture.zip")
        runner = FakeRunner(self.root, fail="upload")
        with self.assertRaisesRegex(core.ManagerError, "draft may remain"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", path, runner)
        self.assertFalse(any("--draft=false" in c for c in runner.calls))

    def test_publish_x86_stamps_bat_zip_copy_and_does_not_mark_latest(self):
        path = self.base / "OZtapM-win32_fixture.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("OZtapM/oztapm.exe", b"MZfixture32")
            archive.writestr("OZtapM/assets/maps/chart.osu", "chart")
            archive.writestr("OZtapM/skins/default/skin.ini", "skin")
        original = path.read_bytes()
        runner = FakeRunner(self.root)
        core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", path, runner)
        upload = next(c for c in runner.calls if c[:3] == ["gh", "release", "upload"])
        copied = Path(upload[4])
        self.assertNotEqual(copied, path)
        self.assertTrue(copied.name.startswith("OZtapM-win32_"))
        core.validate_release(copied, "v0.1.1")
        self.assertEqual(path.read_bytes(), original)
        create = next(c for c in runner.calls if c[:3] == ["gh", "release", "create"])
        self.assertIn("Windows x86", create[create.index("--title") + 1])
        edit = next(c for c in runner.calls if c[:3] == ["gh", "release", "edit"])
        self.assertIn("--latest=false", edit)
        self.assertNotIn("--latest", edit)

    def test_publish_both_architectures_on_one_release(self):
        x86 = release_zip(self.base / "OZtapM-win32_fixture.zip")
        x64 = release_zip(self.base / "OZtapM-win64_fixture.zip")
        runner = FakeRunner(self.root)
        core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", [x86, x64], runner)
        upload = next(c for c in runner.calls if c[:3] == ["gh", "release", "upload"])
        self.assertIn(str(x86.resolve()), upload)
        self.assertIn(str(x64.resolve()), upload)
        self.assertEqual(sum(c[:3] == ["gh", "release", "create"] for c in runner.calls), 1)
        edit = next(c for c in runner.calls if c[:3] == ["gh", "release", "edit"])
        self.assertIn("--latest", edit)

    def test_attach_x86_to_existing_x64_release_without_republishing(self):
        x86 = release_zip(self.base / "OZtapM-win32_fixture.zip")
        runner = FakeRunner(self.root, existing=True, assets=["OZtapM-win64_existing.zip"])
        core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "ignored", x86, runner, attach=True)
        changes = [c[2] for c in runner.calls if c[:2] == ["gh", "release"]]
        self.assertEqual(changes, ["view", "upload"])
        self.assertFalse(any("--clobber" in c for c in runner.calls))

    def test_attach_rejects_another_asset_for_the_same_architecture(self):
        x86 = release_zip(self.base / "OZtapM-win32_fixture.zip")
        runner = FakeRunner(self.root, existing=True, assets=["OZtapM-win32_old.zip"])
        with self.assertRaisesRegex(core.ManagerError, "already has an asset"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", x86, runner, attach=True)
        self.assertFalse(any("upload" in c for c in runner.calls))

    def test_publish_rejects_duplicate_architectures(self):
        paths = [release_zip(self.base / f"OZtapM-win32_{name}.zip") for name in ("a", "b")]
        runner = FakeRunner(self.root)
        with self.assertRaisesRegex(core.ManagerError, "one ZIP per architecture"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", paths, runner)
        self.assertFalse(runner.calls)

    def test_marker_mismatch_blocks_x86_upload(self):
        x86 = release_zip(self.base / "OZtapM-win32_fixture.zip", tag="v0.1.2")
        runner = FakeRunner(self.root)
        with self.assertRaisesRegex(core.ManagerError, "differs"):
            core.publish_release(self.project, core.DEFAULT_REPO, "v0.1.1", "", x86, runner)
        self.assertFalse(runner.calls)

    @unittest.skipUnless(os.name == "nt", "Windows MSVC packaging")
    def test_build_fixture_packs_media_but_not_player_data(self):
        write(self.root, "assets/maps/chart.osu", "chart")
        write(self.root, "assets/maps/stage3-01.osu", "placeholder")
        write(self.root, "assets/maps/delete.mp3", "placeholder")
        write(self.root, "skins/default/skin.ini", "skin")
        write(self.root, "release/previous.zip", "KEEP")
        write(self.root, "release/OZtapM/OZtap DATA/record", "PRIVATE")
        archive = core.build_release(self.project, "v0.2.0", FakeRunner(self.root))
        core.validate_release(archive, "v0.2.0")
        with zipfile.ZipFile(archive) as content:
            names = content.namelist()
            self.assertEqual(content.read("OZtapM/.oztapm-version"), b"v0.2.0")
        self.assertFalse(any("stage3-01" in n or "delete.mp3" in n or "OZtap DATA" in n for n in names))
        self.assertEqual((self.root / "release/previous.zip").read_text(), "KEEP")
        self.assertEqual((self.root / "release/OZtapM/OZtap DATA/record").read_text(), "PRIVATE")

    @unittest.skipUnless(os.name == "nt", "Windows MSVC build")
    def test_failed_build_keeps_source_and_existing_release(self):
        write(self.root, "release/previous.zip", "KEEP")
        with self.assertRaises(core.ManagerError):
            core.build_release(self.project, "v0.2.0", FakeRunner(self.root, fail="rustc"))
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")
        self.assertEqual((self.root / "release/previous.zip").read_text(), "KEEP")
        self.assertEqual(len(list((self.root / "backups").glob("source-manager-*.zip"))), 1)
        self.assertFalse(list((self.root / "release").glob("OZtapM-win64_*.zip")))

    def build_media(self):
        write(self.root, "assets/maps/chart.osu", "chart")
        write(self.root, "skins/default/skin.ini", "skin")
        write(self.root, "app/build.rs", (UPDATES / "tests/fixtures/build.rs").read_bytes())

    def test_build_x86_uses_its_target_installs_it_and_preserves_x64(self):
        self.build_media()
        x64 = write(self.root, f"target/{core.TRIPLE}/release/oztapm.exe", b"KEEP-X64")
        previous = write(self.root, "release/OZtapM-win64_previous.zip", b"KEEP-ZIP")
        portable = write(self.root, "release/OZtapM/oztapm.exe", b"KEEP-PORTABLE")
        runner = FakeRunner(self.root)
        archive = core.build_release(self.project, "v0.2.0", runner, architecture="win32")
        self.assertTrue(archive.name.startswith("OZtapM-win32_v0.2.0_"))
        self.assertIn(["rustup", "target", "add", "i686-pc-windows-msvc"], runner.calls)
        cargo = next(c for c in runner.calls if c[0] == "cargo")
        self.assertEqual(cargo[cargo.index("--target") + 1], "i686-pc-windows-msvc")
        self.assertIn("--locked", cargo)
        core.validate_release(archive, "v0.2.0")
        with zipfile.ZipFile(archive) as content:
            self.assertEqual(content.read("OZtapM/oztapm.exe"), pe_fixture(0x014C))
            self.assertIn("32-bit (x86)", content.read("OZtapM/README.txt").decode())
            self.assertIn("manually", content.read("OZtapM/README.txt").decode())
            self.assertEqual(content.read("OZtapM/.oztapm-version"), b"v0.2.0")
        self.assertEqual(x64.read_bytes(), b"KEEP-X64")
        self.assertEqual(previous.read_bytes(), b"KEEP-ZIP")
        self.assertEqual(portable.read_bytes(), b"KEEP-PORTABLE")
        self.assertFalse(any(c[0] == "gh" for c in runner.calls))

    def test_build_both_architectures_keeps_both_versioned_zips(self):
        self.build_media()
        runner = FakeRunner(self.root, installed="\n".join(target[0] for target in core.BUILD_TARGETS.values()))
        x64 = core.build_release(self.project, "v0.2.0", runner)
        original = x64.read_bytes()
        x86 = core.build_release(self.project, "v0.2.0", runner, architecture="win32")
        self.assertEqual(x64.read_bytes(), original)
        self.assertNotEqual(x64, x86)
        self.assertFalse(any(c[:3] == ["rustup", "target", "add"] for c in runner.calls))
        with zipfile.ZipFile(x64) as content:
            self.assertEqual(content.read("OZtapM/oztapm.exe"), pe_fixture(0x8664))
            self.assertIn("64-bit (x64)", content.read("OZtapM/README.txt").decode())

    def test_build_x86_requires_icon_fix_without_automatically_applying_it(self):
        original = b'fn main() { /* windres currently defaults to x64 */ }'
        path = write(self.root, "app/build.rs", original)
        runner = FakeRunner(self.root)
        with self.assertRaisesRegex(core.ManagerError, "architecture-aware icon fix"):
            core.build_release(self.project, "v0.2.0", runner, architecture="win32")
        self.assertEqual(path.read_bytes(), original)
        self.assertFalse(runner.calls)
        self.assertFalse((self.root / "backups").exists())

    def test_build_invalid_architecture_has_no_side_effects(self):
        runner = FakeRunner(self.root)
        with self.assertRaisesRegex(core.ManagerError, "Choose win32"):
            core.build_release(self.project, "v0.2.0", runner, architecture="arm64")
        self.assertFalse(runner.calls)
        self.assertFalse((self.root / "backups").exists())

    def test_build_x86_rejects_wrong_machine_and_malformed_executable(self):
        self.build_media()
        for output in (pe_fixture(0x8664), b"MZbad", b"Z" * 100,
                       b"MZ" + b"\0" * 62, b"MZ" + b"\0" * 58 + (99999).to_bytes(4, "little")):
            with self.subTest(output=output), self.assertRaises(core.ManagerError):
                core.build_release(self.project, "v0.2.0", FakeRunner(self.root, output=output), architecture="win32")
        self.assertFalse(list((self.root / "release").glob("OZtapM-win32_*.zip")))

    def test_build_x86_target_install_or_compile_failure_never_packages_stale_output(self):
        self.build_media()
        stale = write(self.root, "target/i686-pc-windows-msvc/release/oztapm.exe", pe_fixture(0x014C))
        existing = write(self.root, "release/OZtapM-win32_previous.zip", b"KEEP")
        for failure in ("add", "rustc"):
            with self.subTest(failure=failure), self.assertRaises(core.ManagerError):
                core.build_release(self.project, "v0.2.0", FakeRunner(self.root, fail=failure), architecture="win32")
        self.assertEqual(stale.read_bytes(), pe_fixture(0x014C))
        self.assertEqual(existing.read_bytes(), b"KEEP")
        self.assertEqual(list((self.root / "release").glob("*.zip")), [existing])

    def test_build_x86_preserves_encoded_rustflags_and_excludes_player_data(self):
        self.build_media()
        write(self.root, "assets/maps/delete.mp3", "placeholder")
        write(self.root, "OZtap DATA/private.txt", "PRIVATE")
        runner = FakeRunner(self.root)
        original_stream = runner.stream
        environments = []
        def stream(command, env=None):
            if command[0] == "cargo":
                environments.append(env)
            return original_stream(command, env)
        with patch.dict(os.environ, {"CARGO_ENCODED_RUSTFLAGS": "-C\x1fdebuginfo=1"}), patch.object(runner, "stream", side_effect=stream):
            archive = core.build_release(self.project, "v0.2.0", runner, architecture="win32")
        self.assertEqual(environments[0]["CARGO_ENCODED_RUSTFLAGS"], "-C\x1fdebuginfo=1\x1f-C\x1ftarget-feature=+crt-static")
        with zipfile.ZipFile(archive) as content:
            self.assertFalse(any("private" in n or "delete.mp3" in n for n in content.namelist()))

    def test_import_limit_rejects_large_input(self):
        with patch.object(core, "MAX_FILE", 3):
            with self.assertRaises(core.ManagerError):
                self.import_file(text="too big")

    def test_source_preview_is_read_only_and_excludes_private_folders(self):
        for name in ("assets/maps/song.mp3", "skins/custom/skin.ini", "OZtap DATA/Profiles/private.txt",
                     "updates/new.rs", "target/build.rs", "private.key", ".env"):
            write(self.root, name, "not published")
        runner = SourceRunner(self.root)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, runner=runner)
        self.assertEqual(preview.branch, "main")
        paths = {c.relative for c in preview.changes}
        self.assertIn("app/src/main.rs", paths)
        self.assertIn("Cargo.toml", paths)
        self.assertFalse(any(p.startswith(("updates/", "assets/", "skins/", "OZtap DATA/", "target/")) for p in paths))
        self.assertTrue(all(method == "GET" for method, _, _ in runner.api_calls))
        self.assertFalse((self.root / "backups").exists())

    def test_source_preview_skips_same_files_and_keeps_remote_executable_mode(self):
        remote = [
            {"path": "src/lib.rs", "mode": "100644", "type": "blob", "sha": core.git_blob(b"old engine\n")},
            {"path": "app/src/main.rs", "mode": "100755", "type": "blob", "sha": "different"},
        ]
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", SourceRunner(self.root, remote))
        self.assertNotIn("src/lib.rs", [c.relative for c in preview.changes])
        item = next(c for c in preview.changes if c.relative == "app/src/main.rs")
        self.assertEqual((item.status, item.mode), ("Modified", "100755"))

    def test_source_preview_skips_credentials_and_executables(self):
        write(self.root, "app/src/credentials.txt", "ghp_" + "X" * 36)
        write(self.root, "app/assets/private.pem", "-----BEGIN PRIVATE KEY-----")
        write(self.root, "app/assets/program.exe", b"MZ")
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", SourceRunner(self.root))
        self.assertEqual(len(preview.skipped), 3)
        self.assertTrue(any("Possible credential" in reason for reason in preview.skipped))
        self.assertFalse(any("credentials" in c.relative for c in preview.changes))

    def test_source_publish_one_commit_selected_only_and_no_force(self):
        runner = SourceRunner(self.root)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "feature/source", runner)
        item = next(c for c in preview.changes if c.relative == "app/src/main.rs")
        url = core.publish_source(self.project, preview, [item], "Update game source", runner)
        self.assertTrue(url.endswith("/commit/new-commit"))
        trees = [body for method, path, body in runner.api_calls if method == "POST" and path.endswith("/git/trees")]
        self.assertEqual(trees, [{"base_tree": "old-tree", "tree": [{"path": item.relative, "mode": "100644", "type": "blob", "sha": item.blob}]}])
        commits = [body for method, path, body in runner.api_calls if method == "POST" and path.endswith("/git/commits")]
        self.assertEqual(commits, [{"message": "Update game source", "tree": "new-tree", "parents": ["old-head"]}])
        patches = [(path, body) for method, path, body in runner.api_calls if method == "PATCH"]
        self.assertEqual(patches, [(f"repos/{core.DEFAULT_REPO}/git/refs/heads/feature%2Fsource", {"sha": "new-commit", "force": False})])
        audit_path = next((self.root / "backups").glob("source-publish-*/publish.json"))
        self.assertEqual(json.loads(audit_path.read_text())["state"], "published")
        self.assertFalse(list((self.root / ".oztapm-manager/source-api").glob("*.json")))
        self.assertEqual((self.root / "app/src/main.rs").read_text(), "old main\n")

    def test_source_publish_blocks_local_changes_after_preview(self):
        runner = SourceRunner(self.root)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)
        write(self.root, "app/src/main.rs", "newer work")
        item = next(c for c in preview.changes if c.relative == "app/src/main.rs")
        with self.assertRaisesRegex(core.ManagerError, "Local file changed"):
            core.publish_source(self.project, preview, [item], "Update", runner)
        self.assertTrue(all(m == "GET" for m, _, _ in runner.api_calls))

    def test_source_publish_blocks_branch_change_before_upload(self):
        runner = SourceRunner(self.root, move_at=2)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)
        with self.assertRaisesRegex(core.ManagerError, "changed since preview"):
            core.publish_source(self.project, preview, list(preview.changes), "Update", runner)
        self.assertTrue(all(m == "GET" for m, _, _ in runner.api_calls))

    def test_source_publish_blocks_branch_change_during_upload(self):
        runner = SourceRunner(self.root, move_at=3)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)
        with self.assertRaisesRegex(core.ManagerError, "changed during upload"):
            core.publish_source(self.project, preview, list(preview.changes), "Update", runner)
        self.assertFalse(any(m == "PATCH" for m, _, _ in runner.api_calls))

    def test_source_publish_handles_protected_branch_without_force(self):
        runner = SourceRunner(self.root, reject_update=True)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)
        with self.assertRaisesRegex(core.ManagerError, "Branch update was not confirmed"):
            core.publish_source(self.project, preview, list(preview.changes), "Update", runner)
        self.assertEqual(sum(m == "PATCH" for m, _, _ in runner.api_calls), 1)
        self.assertFalse(any(body.get("force") for m, _, body in runner.api_calls if m == "PATCH"))

    def test_source_branch_and_commit_validation(self):
        for value in ("-main", "main..old", "a//b", "main.lock", "main;command", "a/../b"):
            with self.subTest(value=value), self.assertRaises(core.ManagerError):
                core.branch_name(value)
        runner = SourceRunner(self.root)
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)
        for message in ("", "a\nb", "x" * 201):
            with self.assertRaises(core.ManagerError):
                core.publish_source(self.project, preview, list(preview.changes), message, runner)

    def test_source_preview_rejects_remote_link_parent(self):
        remote = [{"path": "app", "mode": "120000", "type": "blob", "sha": "link"}]
        preview = core.preview_source(self.project, core.DEFAULT_REPO, "main", SourceRunner(self.root, remote))
        self.assertFalse(any(c.relative.startswith("app/") for c in preview.changes))
        self.assertTrue(any("parent is a file/link" in s for s in preview.skipped))

    def test_versions_read_only_comparison_recommends_new_unused_tag(self):
        runner = VersionRunner(self.root)
        before = {p.relative_to(self.root).as_posix(): p.read_bytes() for p in self.root.rglob("*") if p.is_file()}
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.1.0", runner=runner)
        self.assertEqual((report.local, report.remote, report.stable, report.suggested), ("0.1.0", "0.1.0", "v0.1.0", "v0.1.1"))
        self.assertIn("already reserved", report.text)
        self.assertIn("equal version numbers do not prove equal code", report.text)
        after = {p.relative_to(self.root).as_posix(): p.read_bytes() for p in self.root.rglob("*") if p.is_file()}
        self.assertEqual(before, after)
        self.assertTrue(all(method == "GET" for method, _, _ in runner.api_calls))
        manifest_endpoints = [path for _, path, _ in runner.api_calls if "/contents/" in path]
        self.assertTrue(all(path.endswith("?ref=old-head") for path in manifest_endpoints))

    def test_versions_numeric_order_and_all_release_pages(self):
        releases = [[{"tag_name": "v0.9.0"}], [{"tag_name": "v0.10.0"}]]
        runner = VersionRunner(self.root, releases=releases, tags=[[{"name": "v0.10.0"}]])
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.9.1", runner=runner)
        self.assertEqual(report.stable, "v0.10.0")
        self.assertEqual(report.suggested, "v0.10.1")
        self.assertIn("not newer than", report.text)

    def test_versions_drafts_and_prereleases_not_stable_but_reserve_tags(self):
        runner = VersionRunner(self.root, releases=[[
            {"tag_name": "v0.1.0"}, {"tag_name": "v0.2.0", "draft": True},
            {"tag_name": "v0.3.0", "prerelease": True}, {"tag_name": "nightly"},
        ]])
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.2.0", runner=runner)
        self.assertEqual(report.stable, "v0.1.0")
        self.assertEqual(report.suggested, "v0.3.1")
        self.assertIn("already reserved", report.text)

    def test_versions_no_releases_does_not_claim_missing_or_offline_are_current(self):
        runner = VersionRunner(self.root, releases=[[]], tags=[[]])
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.1.0", runner=runner)
        self.assertIsNone(report.stable)
        self.assertEqual(report.suggested, "v0.1.0")
        self.assertIn("No numeric published stable release", report.text)
        self.assertIn("cannot compare", report.text)

    def test_versions_branch_ahead_warns_before_source_upload(self):
        runner = VersionRunner(self.root, remote_version="0.4.0")
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.1.1", runner=runner)
        self.assertIn("Review/update your local source first", report.text)
        self.assertIn("cannot tell which code is newer", report.text)
        self.assertEqual(report.suggested, "v0.4.0")

    def test_versions_local_ahead_of_release(self):
        write(self.root, "app/Cargo.toml", '[package]\nversion="0.5.0"')
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.5.0", runner=VersionRunner(self.root))
        self.assertIn("local package version is ahead", report.text)
        self.assertEqual(report.suggested, "v0.5.0")

    def test_versions_same_source_does_not_suggest_unnecessary_source_upload(self):
        remote = [{"path": p.relative_to(self.root).as_posix(), "mode": "100644", "type": "blob", "sha": core.git_blob(p.read_bytes())}
                  for p in self.project.source_files()]
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.1.1", runner=VersionRunner(self.root, remote=remote))
        self.assertEqual(report.differences, 0)
        self.assertIn("A source upload is not needed", report.text)
        self.assertIn("remote-only files", report.text)

    def test_versions_missing_remote_manifest_is_warning(self):
        report = core.check_versions(self.project, core.DEFAULT_REPO, runner=VersionRunner(self.root, manifests={}))
        self.assertIsNone(report.remote)
        self.assertTrue(any("branch package version unavailable" in w for w in report.warnings))

    def test_versions_workspace_inheritance(self):
        write(self.root, "app/Cargo.toml", '[package]\nname="oztapm-app"\nversion.workspace=true')
        write(self.root, "Cargo.toml", '[workspace.package]\nversion="0.2.0"')
        manifests = {"app/Cargo.toml": b'[package]\nversion.workspace=true',
                     "Cargo.toml": b'[workspace.package]\nversion="0.3.0"'}
        report = core.check_versions(self.project, core.DEFAULT_REPO, runner=VersionRunner(self.root, manifests=manifests))
        self.assertEqual((report.local, report.remote), ("0.2.0", "0.3.0"))

    def test_versions_zip_marker_mismatch_and_missing_marker_reported(self):
        x86 = release_zip(self.base / "OZtapM-win32_fixture.zip", tag="v0.2.0")
        x64 = self.base / "OZtapM-win64_fixture.zip"
        with zipfile.ZipFile(x64, "w") as archive:
            archive.writestr("OZtapM/oztapm.exe", b"MZ")
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.1.1", archives=(x86, x64), runner=VersionRunner(self.root))
        self.assertTrue(any("ZIP marker v0.2.0 differs" in w for w in report.warnings))
        self.assertIn("no marker; upload stamps a copy", report.text)

    def test_versions_existing_tag_without_release_reserves_version(self):
        runner = VersionRunner(self.root, tags=[[{"name": "v0.2.0"}]], releases=[[]])
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="v0.2.0", runner=runner)
        self.assertIsNone(report.stable)
        self.assertEqual(report.suggested, "v0.2.1")
        self.assertIn("already reserved", report.text)

    def test_versions_supports_read_only_repository_permissions(self):
        runner = VersionRunner(self.root, read_only=True)
        report = core.check_versions(self.project, core.DEFAULT_REPO, runner=runner)
        self.assertEqual(report.local, "0.1.0")
        with self.assertRaisesRegex(core.ManagerError, "write access"):
            core.preview_source(self.project, core.DEFAULT_REPO, "main", runner)

    def test_versions_invalid_prerelease_and_invalid_proposed_not_compared_as_stable(self):
        write(self.root, "app/Cargo.toml", '[package]\nversion="0.2.0-beta.1"')
        report = core.check_versions(self.project, core.DEFAULT_REPO, proposed="bad-tag", runner=VersionRunner(self.root))
        self.assertIn("cannot compare", report.text)
        self.assertIn("Choose a planned tag", report.text)
        self.assertEqual(report.suggested, "v0.1.1")

    def test_versions_network_error_fails_instead_of_claiming_up_to_date(self):
        runner = VersionRunner(self.root)
        with patch.object(runner, "capture", side_effect=core.ManagerError("Network unavailable")):
            with self.assertRaises(core.ManagerError):
                core.check_versions(self.project, core.DEFAULT_REPO, runner=runner)


if __name__ == "__main__":
    unittest.main()
