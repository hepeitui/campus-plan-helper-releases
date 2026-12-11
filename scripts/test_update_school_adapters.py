# 回归教务资源更新器的合并、安全校验与失败恢复行为。
# 以临时资源树及内存归档替代远程输入，覆盖本地补丁保留、恶意路径和事务回滚。
import argparse
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import yaml

SPEC = importlib.util.spec_from_file_location("updater", Path(__file__).with_name("update-school-adapters.py"))
u = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(u)
OLD, NEW = "a" * 40, "b" * 40


# 构造一所学校的最小资源树，允许每个用例自定义脚本内容和适配器 ID。
def sources(script=b"old", adapter_id="S_01"):
    return {
        "LICENSE": b"MIT fixture copyright",
        "index/root_index.yaml": yaml.safe_dump({"schools": [{"id": "S", "name": "School", "initial": "S", "resource_folder": "S"}]}).encode(),
        "resources/S/adapters.yaml": yaml.safe_dump({"adapters": [{"adapter_id": adapter_id, "adapter_name": "Adapter", "asset_js_path": "school.js", "category": "school"}]}).encode(),
        "resources/S/school.js": script,
    }


# 将测试资源放在统一的顶层目录下，打包成内存中的 ZIP 字节。
def archive(files):
    body = io.BytesIO()
    with zipfile.ZipFile(body, "w", zipfile.ZIP_DEFLATED) as output:
        for name, data in files.items():
            member = zipfile.ZipInfo("fixture")
            member.filename = "warehouse/" + name
            output.writestr(member, data)
    return body.getvalue()


class UpdaterTests(unittest.TestCase):
    # 为每个用例准备临时资源目录、上游旧版本和新版本，以及待更新的 Rust 索引。
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.destination = self.root / "src-tauri/school-adapters"
        self.lookup = self.root / "src-tauri/src/school_adapter_resources.rs"
        self.lookup.parent.mkdir(parents=True)
        self.lookup.write_bytes(b"original lookup")
        self.original = sources()
        local = dict(self.original)
        local["provenance.json"] = json.dumps({"revision": OLD, "counts": {}, "sha256": {name: u.digest(data) for name, data in self.original.items()}}).encode()
        u.write_tree(self.destination, local)
        self.latest = sources(b"new")
        self.requests = []

    # 记录模拟请求，并按请求地址返回最新提交标识或对应版本的资源归档。
    def fetch(self, url):
        self.requests.append(url)
        if url == u.API:
            return json.dumps({"sha": NEW}).encode()
        return archive(self.original if url == u.ARCHIVE + OLD else self.latest)

    # 使用临时资源目录和模拟下载执行更新，并转交用例指定的选项。
    def update(self, **kwargs):
        return u.update(self.root, fetch=self.fetch, **kwargs)

    # 确认首次更新能从旧归档恢复上游基线，后续可复用记录的摘要并保留本地资料。
    def test_original_baseline_preserves_patch_and_other_local_resources(self):
        script = self.destination / "resources/S/school.js"
        script.write_bytes(b"local patch")
        (self.destination / "NOTICE.md").write_bytes(b"local notice")
        (self.destination / "resources/S/orphan.js").write_bytes(b"local orphan")
        result = self.update()
        self.assertIn("resources/S/school.js", result["protectedPaths"])
        self.assertEqual(script.read_bytes(), b"local patch")
        self.assertEqual((self.destination / "NOTICE.md").read_bytes(), b"local notice")
        provenance = json.loads((self.destination / "provenance.json").read_bytes())
        self.assertEqual(provenance["upstreamSha256"]["resources/S/school.js"], u.digest(b"new"))
        self.assertIn("resources/S/orphan.js", provenance["unreferencedScripts"])
        self.assertIn(u.ARCHIVE + OLD, self.requests)
        self.requests.clear()
        self.latest = sources(b"newer")
        self.update(revision=NEW)
        self.assertNotIn(u.ARCHIVE + OLD, self.requests)
        self.assertEqual(script.read_bytes(), b"local patch")

    # 确认未被本地修改的脚本采用上游新内容，同时生成对应的目录和 Rust 索引。
    def test_unchanged_resources_apply_and_real_lookup_is_generated(self):
        self.update()
        self.assertEqual((self.destination / "resources/S/school.js").read_bytes(), b"new")
        self.assertIn(b'"S_01" => Some(include_str!', self.lookup.read_bytes())
        self.assertEqual(json.loads((self.destination / "catalog.json").read_bytes())["revision"], NEW)

    # 确认只检查模式会验证合并结果，但不改资源、Rust 索引或检查缓存。
    def test_check_validates_but_changes_no_source_or_marker(self):
        before = u.inventory(self.destination)
        args = argparse.Namespace(automatic=True, check=True, revision=None)
        result = u.run(args, root=self.root, fetch=self.fetch)
        self.assertEqual(result["status"], "checked")
        self.assertEqual(u.inventory(self.destination), before)
        self.assertEqual(self.lookup.read_bytes(), b"original lookup")
        self.assertFalse((self.root / ".cache/school-adapter-update/check.json").exists())

    # 确认不会恢复本地删除的脚本；若它仍被引用，整次更新应中止。
    def test_deletion_is_protected_and_missing_reference_aborts(self):
        (self.destination / "resources/S/school.js").unlink()
        before = u.inventory(self.destination)
        with self.assertRaises(u.UpdateError):
            self.update()
        self.assertEqual(u.inventory(self.destination), before)

    # 确认提交前发现本地文件有并发修改时，会中止更新并保留该修改。
    def test_concurrent_source_edit_aborts(self):
        script = self.destination / "resources/S/school.js"
        with self.assertRaisesRegex(u.UpdateError, "changed during"):
            self.update(before_commit=lambda: script.write_bytes(b"concurrent"))
        self.assertEqual(script.read_bytes(), b"concurrent")
        self.assertEqual(self.lookup.read_bytes(), b"original lookup")

    # 确认替换 Rust 索引失败时，会恢复原有资源目录。
    def test_failed_lookup_replace_rolls_back_resources(self):
        before = u.inventory(self.destination)
        with patch.object(u.os, "replace", side_effect=PermissionError("locked")):
            with self.assertRaises(PermissionError):
                self.update()
        self.assertEqual(u.inventory(self.destination), before)
        self.assertEqual(self.lookup.read_bytes(), b"original lookup")

    # 确认自动检查会缓存预期失败的告警，但不会把程序错误降级为告警。
    def test_auto_warning_cache_and_programmer_failure_visibility(self):
        args = argparse.Namespace(automatic=True, check=False, revision=None)
        # 模拟下载不可用，触发自动检查的预期失败分支。
        def offline(url):
            raise u.UpdateError("offline")
        result = u.run(args, root=self.root, fetch=offline, now=lambda: 100)
        self.assertEqual(result["status"], "warning")
        result = u.run(args, root=self.root, fetch=self.fetch, now=lambda: 101)
        self.assertEqual(result["previousStatus"], "warning")
        self.assertEqual(self.requests, [])
        # 注入内部断言失败，确认非预期异常会向调用方传播。
        def broken(url):
            raise AssertionError("programmer bug")
        with self.assertRaises(AssertionError):
            u.run(args, root=self.root, fetch=broken, now=lambda: 86501)

    # 确认离线环境开关只跳过自动检查，不阻止手动更新。
    def test_offline_environment_only_bypasses_auto(self):
        args = argparse.Namespace(automatic=True, check=False, revision=None)
        with patch.dict(u.os.environ, {"CAMPUS_ADAPTER_UPDATE": "0"}):
            self.assertEqual(u.run(args, root=self.root, fetch=self.fetch)["status"], "offline")
            self.assertEqual(self.requests, [])
            args.automatic = False
            self.assertEqual(u.run(args, root=self.root, fetch=self.fetch)["status"], "applied")

    # 确认含不安全字符的适配器 ID 会被拦截，现有 Rust 索引保持不变。
    def test_malicious_metadata_never_reaches_rust_lookup(self):
        for identifier in ['bad"; panic!(); //', "bad\\id", "bad\nline"]:
            with self.subTest(identifier=identifier):
                self.latest = sources(adapter_id=identifier)
                with self.assertRaises(u.UpdateError):
                    self.update()
                self.assertEqual(self.lookup.read_bytes(), b"original lookup")

    # 确认归档不接受不安全路径、仅大小写不同的重名条目或符号链接。
    def test_archive_rejects_unsafe_names_duplicates_and_symlinks(self):
        for name in ("../evil", "/absolute", "resources/S/a\\b.js", "resources/S/file:ads", "resources/S/NUL.js", "resources/S/foo. "):
            with self.subTest(name=name), self.assertRaises(u.UpdateError):
                u.unpack(archive({name: b"bad"}))
        with self.assertRaises(u.UpdateError):
            u.unpack(archive({"resources/S/A.js": b"a", "resources/S/a.js": b"b"}))
        body = io.BytesIO()
        with zipfile.ZipFile(body, "w") as output:
            member = zipfile.ZipInfo("warehouse/link")
            member.external_attr = 0o120777 << 16
            output.writestr(member, "target")
        with self.assertRaises(u.UpdateError):
            u.unpack(body.getvalue())

    # 确认许可证变更、空学校列表和重复 YAML 键都会阻止更新且不改本地资源。
    def test_invalid_license_schema_and_duplicate_ids_leave_source_unchanged(self):
        before = u.inventory(self.destination)
        for mutate in (
            lambda f: f.update({"LICENSE": b"different license"}),
            lambda f: f.update({"index/root_index.yaml": b"schools: []"}),
            lambda f: f.update({"resources/S/adapters.yaml": b"adapters: []\nadapters: []"}),
        ):
            self.latest = sources(b"new")
            mutate(self.latest)
            with self.assertRaises(u.UpdateError):
                self.update()
            self.assertEqual(u.inventory(self.destination), before)

    # 确认指定提交的更新既不查询最新提交，也不留下阻止后续检查的缓存。
    def test_explicit_revision_does_not_suppress_next_latest_check(self):
        args = argparse.Namespace(automatic=False, check=False, revision=NEW)
        u.run(args, root=self.root, fetch=self.fetch)
        self.assertNotIn(u.API, self.requests)
        self.assertFalse((self.root / ".cache/school-adapter-update/check.json").exists())

    # 确认适配器 YAML 的本地改动得到保留，已删除的未引用脚本不会被恢复。
    def test_protected_yaml_and_intentionally_deleted_unreferenced_script(self):
        metadata_path = self.destination / "resources/S/adapters.yaml"
        metadata_path.write_bytes(metadata_path.read_bytes() + b"\n# local maintenance\n")
        self.original["resources/S/orphan.js"] = b"original orphan"
        self.latest["resources/S/orphan.js"] = b"changed orphan"
        result = self.update()
        self.assertIn("resources/S/orphan.js", result["protectedPaths"])
        self.assertFalse((self.destination / "resources/S/orphan.js").exists())
        self.assertTrue(metadata_path.read_bytes().endswith(b"# local maintenance\n"))

    # 确认目录大小写冲突、重复适配器 ID 和不安全的脚本路径会阻止写入。
    def test_case_alias_paths_duplicate_adapter_ids_and_script_injection_abort(self):
        before = u.inventory(self.destination)
        self.latest["resources/s/extra.js"] = b"alias"
        with self.assertRaises(u.UpdateError):
            self.update()
        self.latest = sources()
        value = yaml.safe_load(self.latest["resources/S/adapters.yaml"])
        value["adapters"] *= 2
        self.latest["resources/S/adapters.yaml"] = yaml.safe_dump(value).encode()
        with self.assertRaises(u.UpdateError):
            self.update()
        for malicious in ['bad".js', "folder/../bad.js", "CON.js", "bad\\n.js"]:
            value["adapters"] = [dict(value["adapters"][0], asset_js_path=malicious)]
            self.latest["resources/S/adapters.yaml"] = yaml.safe_dump(value).encode()
            with self.assertRaises(u.UpdateError):
                self.update()
        self.assertEqual(u.inventory(self.destination), before)
        self.assertEqual(self.lookup.read_bytes(), b"original lookup")

    # 确认归档中的单文件大小受限，更新锁不允许重复获取并会在退出时释放。
    def test_archive_limits_and_lock_exclusion(self):
        with patch.object(u, "MAX_FILE", 3):
            with self.assertRaises(u.UpdateError):
                u.unpack(archive(sources()))
        lock = self.root / ".cache/school-adapter-update/lock"
        with u.locked(lock):
            with self.assertRaises(u.UpdateError):
                with u.locked(lock):
                    self.fail("second updater acquired lock")
        self.assertFalse(lock.exists())


if __name__ == "__main__":
    unittest.main()
