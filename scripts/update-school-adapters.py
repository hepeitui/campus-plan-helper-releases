#!/usr/bin/env python3
"""Fetch and three-way merge public upstream resources before development builds."""
# 更新公开教务适配资源：受限下载上游快照，校验归档后按历史基线三方合并并更新清单。
# 保留本地修改与未引用脚本，以锁和事务式写入保护失败回滚，不无条件覆盖本地适配器。
import argparse
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
import zlib

import yaml

REPOSITORY = "https://github.com/ShiGuangSchedule/shiguang_warehouse"
API = "https://api.github.com/repos/ShiGuangSchedule/shiguang_warehouse/commits/main"
ARCHIVE = "https://codeload.github.com/ShiGuangSchedule/shiguang_warehouse/zip/"
SHA = re.compile(r"[0-9a-f]{40}\Z")
MAX_BODY = 32 * 1024 * 1024
MAX_TOTAL = 96 * 1024 * 1024
MAX_FILE = 4 * 1024 * 1024
ROOT = Path(__file__).resolve().parents[1]


class UpdateError(Exception):
    """表示预期内的远端数据、校验或事务错误。"""


# 计算资源字节的 SHA-256 十六进制摘要，供三方合并判断内容是否变化。
def digest(data):
    return hashlib.sha256(data).hexdigest()


# 校验资源名为安全的相对路径，并拒绝会在 Windows 上产生别名的名称。
def safe_path(name):
    if not isinstance(name, str) or not name or any(c in name for c in '\\:"<>|?*') or any(ord(c) < 32 for c in name):
        raise UpdateError("Unsafe resource path: " + repr(name))
    path = PurePosixPath(name)
    if path.is_absolute() or any(p in ("", ".", "..") for p in name.split("/")):
        raise UpdateError("Unsafe resource path: " + name)
    for part in path.parts:
        if part.endswith((".", " ")) or re.fullmatch(r"(?i:CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9¹²³]|LPT[1-9¹²³])(?:\..*)?", part):
            raise UpdateError("Windows-aliased resource path: " + name)
    return name


class NoRedirect(urllib.request.HTTPRedirectHandler):
    # 拒绝下载重定向，确保请求只访问已批准的上游地址。
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise UpdateError("Unexpected download redirect")


# 仅从批准的上游接口或指定提交归档下载数据，并限制等待时间和响应大小。
def download(url):
    if url != API and not (url.startswith(ARCHIVE) and SHA.fullmatch(url[len(ARCHIVE):])):
        raise UpdateError("Unapproved upstream URL")
    request = urllib.request.Request(url, headers={"User-Agent": "campus-plan-helper-development-updater", "Accept": "application/vnd.github+json"})
    try:
        with urllib.request.build_opener(NoRedirect).open(request, timeout=30) as response:
            body = response.read(MAX_BODY + 1)
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        raise UpdateError("Download failed: " + str(error)) from error
    if len(body) > MAX_BODY:
        raise UpdateError("Download exceeds size limit")
    return body


# 在内存中校验 ZIP 条目的路径、类型和展开大小，只返回适配器相关文件。
def unpack(body):
    result = {}
    seen = set()
    total = 0
    try:
        with zipfile.ZipFile(io.BytesIO(body)) as archive:
            members = archive.infolist()
            if len(members) > 20000:
                raise UpdateError("Too many archive members")
            root = None
            for member in members:
                if member.orig_filename != member.filename:
                    raise UpdateError("Archive member name was normalized by ZIP parser")
                name = member.filename[:-1] if member.is_dir() else member.filename
                safe_path(name)
                parts = name.split("/", 1)
                root = root or parts[0]
                if parts[0] != root or name.casefold() in seen:
                    raise UpdateError("Duplicate or inconsistent archive member")
                seen.add(name.casefold())
                mode = member.external_attr >> 16
                if stat.S_ISLNK(mode) or (stat.S_IFMT(mode) not in (0, stat.S_IFREG, stat.S_IFDIR)):
                    raise UpdateError("Non-regular archive member")
                if member.is_dir():
                    continue
                if len(parts) != 2 or member.flag_bits & 1:
                    raise UpdateError("Invalid archive member")
                total += member.file_size
                if member.file_size > MAX_FILE or total > MAX_TOTAL or member.file_size > max(member.compress_size * 500, 1024 * 1024):
                    raise UpdateError("Archive expansion exceeds limits")
                data = archive.read(member)
                relative = parts[1]
                if relative == "LICENSE" or relative == "index/root_index.yaml" or relative.startswith("resources/"):
                    result[relative] = data
    except (zipfile.BadZipFile, RuntimeError, NotImplementedError, EOFError, UnicodeError, zlib.error) as error:
        raise UpdateError("Invalid upstream archive: " + str(error)) from error
    return result


# 解析 JSON 元数据，并将编码或格式错误统一报告为更新错误。
def load_json(data):
    try:
        return json.loads(data)
    except (ValueError, UnicodeError) as error:
        raise UpdateError("Invalid JSON metadata") from error


# 用安全加载器读取 YAML 元数据，要求顶层是映射且所有键都是不重复的字符串。
def metadata(data):
    class UniqueLoader(yaml.SafeLoader):
        pass

    # 构造 YAML 映射，拒绝非字符串键和会覆盖已有值的重复键。
    def mapping(loader, node):
        result = {}
        for key_node, value_node in node.value:
            key = loader.construct_object(key_node)
            if not isinstance(key, str) or key in result:
                raise UpdateError("Duplicate or non-string YAML key")
            result[key] = loader.construct_object(value_node)
        return result

    UniqueLoader.add_constructor(yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG, mapping)
    try:
        value = yaml.load(data, Loader=UniqueLoader)
    except (yaml.YAMLError, UnicodeError, RecursionError) as error:
        raise UpdateError("Invalid YAML metadata") from error
    if not isinstance(value, dict):
        raise UpdateError("Metadata must be a mapping")
    return value


# 校验资源路径是否冲突、学校和适配器结构是否完整、脚本引用是否存在，并返回学校数。
def validate(files):
    aliases = {}
    file_names = set(files)
    for name in files:
        safe_path(name)
        parts = name.split("/")
        for index in range(1, len(parts) + 1):
            prefix = "/".join(parts[:index])
            previous = aliases.setdefault(prefix.casefold(), prefix)
            if previous != prefix or (index < len(parts) and prefix in file_names):
                raise UpdateError("Conflicting managed paths: " + name)
    if "LICENSE" not in files or "index/root_index.yaml" not in files:
        raise UpdateError("Missing upstream license or root index")
    root = metadata(files["index/root_index.yaml"])
    schools = root.get("schools")
    if not isinstance(schools, list) or not schools:
        raise UpdateError("Invalid school list")
    ids, adapters, folders = set(), set(), set()
    for school in schools:
        if not isinstance(school, dict):
            raise UpdateError("Invalid school metadata")
        for field in ("id", "name", "initial", "resource_folder"):
            if not isinstance(school.get(field), str) or not school[field]:
                raise UpdateError("Invalid school field: " + field)
        identifier = school["id"]
        if identifier in ids:
            raise UpdateError("Duplicate school id: " + identifier)
        ids.add(identifier)
        folder = "resources/" + safe_path(school["resource_folder"]) + "/"
        if folder.casefold() in folders:
            raise UpdateError("Duplicate school resource folder")
        folders.add(folder.casefold())
        if identifier == "GLOBAL_TOOLS":
            continue
        path = folder + "adapters.yaml"
        if path not in files:
            raise UpdateError("Missing adapter metadata: " + path)
        entries = metadata(files[path]).get("adapters")
        if entries is None:
            entries = []
        if not isinstance(entries, list):
            raise UpdateError("Invalid adapter list")
        for entry in entries:
            if not isinstance(entry, dict):
                raise UpdateError("Invalid adapter metadata")
            for field in ("adapter_id", "adapter_name", "asset_js_path", "category"):
                if not isinstance(entry.get(field), str) or not entry[field]:
                    raise UpdateError("Invalid adapter field: " + field)
            aid = entry["adapter_id"]
            if not re.fullmatch(r"[A-Za-z0-9_.-]+", aid) or aid in adapters:
                raise UpdateError("Invalid or duplicate adapter id: " + aid)
            adapters.add(aid)
            script = folder + safe_path(entry["asset_js_path"])
            if not script.endswith(".js") or script not in files:
                raise UpdateError("Missing adapter script: " + script)
            for field in ("import_url", "maintainer", "description"):
                if entry.get(field) is not None and not isinstance(entry[field], str):
                    raise UpdateError("Invalid adapter field: " + field)
    return len(schools)


# 读取本地资源为相对路径到字节的映射，用于合并和并发检查；不允许符号链接。
def inventory(directory):
    result = {}
    for path in directory.rglob("*"):
        if path.is_symlink():
            raise UpdateError("Symlink in local resources")
        if path.is_file():
            name = path.relative_to(directory).as_posix()
            safe_path(name)
            result[name] = path.read_bytes()
    return result


# 加载同目录的资源生成脚本，复用目录清单和 Rust 索引的生成逻辑。
def vendor_module():
    spec = importlib.util.spec_from_file_location("school_adapter_vendor", Path(__file__).with_name("vendor-school-adapters.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# 按通过校验的相对路径将文件写入目标目录，并创建缺失的父目录。
def write_tree(directory, files):
    for name, data in files.items():
        path = directory / safe_path(name)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)


# 以上次上游版本为基线合并新资源并保护本地改动；检查模式到验证为止，不替换现有文件。
def update(root=ROOT, *, revision=None, check=False, fetch=download, before_commit=None):
    destination = root / "src-tauri/school-adapters"
    lookup = root / "src-tauri/src/school_adapter_resources.rs"
    original = inventory(destination)
    old_lookup = lookup.read_bytes()
    provenance = load_json(original["provenance.json"])
    if not isinstance(provenance, dict) or not isinstance(provenance.get("counts"), dict):
        raise UpdateError("Invalid local provenance metadata")
    old_revision = provenance.get("revision")
    if not isinstance(old_revision, str) or not SHA.fullmatch(old_revision):
        raise UpdateError("Invalid previous upstream revision")
    if revision is None:
        response = load_json(fetch(API))
        revision = response.get("sha") if isinstance(response, dict) else None
    if not isinstance(revision, str) or not SHA.fullmatch(revision):
        raise UpdateError("Upstream revision must be a 40-character lowercase commit SHA")
    latest = unpack(fetch(ARCHIVE + revision))
    upstream_count = validate(latest)
    if latest["LICENSE"].strip() != original["LICENSE"].strip():
        raise UpdateError("Upstream LICENSE changed; explicit license review required")
    baseline = provenance.get("upstreamSha256")
    if baseline is None:
        previous = latest if revision == old_revision else unpack(fetch(ARCHIVE + old_revision))
        validate(previous)
        baseline = {name: digest(data) for name, data in previous.items()}
    if not isinstance(baseline, dict) or any(not isinstance(key, str) or not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value) for key, value in baseline.items()):
        raise UpdateError("Invalid original upstream hash inventory")
    for name in baseline:
        safe_path(name)
    merged = dict(original)
    protected = []
    excluded = tuple("resources/" + school["resource_folder"] + "/" for school in metadata(latest["index/root_index.yaml"])["schools"] if school["id"] == "GLOBAL_TOOLS")
    for name, data in latest.items():
        if name.startswith(excluded):
            continue
        current = original.get(name)
        if name in baseline:
            allowed = current is not None and digest(current) == baseline[name]
        else:
            allowed = current is None
        if allowed:
            merged[name] = data
        elif current != data:
            protected.append(name)
    provenance.update({"repository": REPOSITORY, "revision": revision, "archiveUrl": ARCHIVE + revision,
                       "upstreamSha256": {name: digest(data) for name, data in sorted(latest.items())}})
    provenance.setdefault("counts", {}).update({"upstreamRootNodes": upstream_count,
                                               "upstreamScripts": sum(name.endswith(".js") for name in latest)})
    vendor = vendor_module()
    merged["provenance.json"] = vendor.encode_json(provenance)
    validate(merged)
    with tempfile.TemporaryDirectory(prefix="school-adapter-stage-", dir=destination.parent) as temporary:
        stage = Path(temporary) / "resources"
        stage.mkdir()
        write_tree(stage, merged)
        try:
            generated = vendor.generate(stage)
            rust = vendor.rust_lookup(load_json(generated["catalog.json"])).encode("utf-8")
        except (ValueError, OSError, yaml.YAMLError) as error:
            raise UpdateError("Merged catalog validation failed: " + str(error)) from error
        for name in ("catalog.json", "provenance.json"):
            (stage / name).write_bytes(generated[name])
        if not check:
            if before_commit:
                before_commit()
            if inventory(destination) != original or lookup.read_bytes() != old_lookup:
                raise UpdateError("Local resources changed during update; nothing applied")
            staged_lookup = Path(temporary) / "lookup.rs"
            staged_lookup.write_bytes(rust)
            backup = Path(temporary) / "backup"
            destination.rename(backup)
            try:
                stage.rename(destination)
                os.replace(staged_lookup, lookup)
            except OSError:
                if destination.exists():
                    shutil.rmtree(destination)
                backup.rename(destination)
                raise
    return {"status": "checked" if check else "applied", "revision": revision, "protectedPaths": sorted(protected), "upstreamRootNodes": upstream_count}


# 在更新期间独占锁文件，防止并行更新，并在离开上下文时释放锁。
@contextlib.contextmanager
def locked(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        descriptor = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError as error:
        raise UpdateError("Another updater is active (remove stale lock only after checking its process): " + str(path)) from error
    try:
        os.write(descriptor, str(os.getpid()).encode())
        os.close(descriptor)
        yield
    finally:
        path.unlink()


# 根据自动、手动或检查模式运行更新，按需复用检查缓存并在自动模式下报告预期故障。
def run(args, *, root=ROOT, fetch=download, now=time.time):
    cache = root / ".cache/school-adapter-update/check.json"
    if args.automatic and os.environ.get("CAMPUS_ADAPTER_UPDATE") == "0":
        return {"status": "offline", "message": "Automatic upstream check disabled; retaining local resources"}
    with locked(root / ".cache/school-adapter-update/lock"):
        if args.automatic and not args.check and args.revision is None and cache.exists():
            try:
                cached = json.loads(cache.read_bytes())
                age = now() - cached["checkedAt"]
                if 0 <= age < 86400:
                    return {"status": "warning" if cached["status"] == "warning" else "cached", "message": "Recent upstream check reused; retaining local resources", "previousStatus": cached["status"]}
            except (ValueError, KeyError, TypeError):
                pass
        try:
            result = update(root, revision=args.revision, check=args.check, fetch=fetch)
        except (UpdateError, OSError) as error:
            if not args.automatic:
                raise
            result = {"status": "warning", "message": str(error) + "; retaining previous resources"}
        if not args.check and args.revision is None:
            try:
                cache.parent.mkdir(parents=True, exist_ok=True)
                temporary = cache.with_suffix(".tmp")
                temporary.write_text(json.dumps({"checkedAt": now(), "status": result["status"]}), encoding="utf-8")
                os.replace(temporary, cache)
            except OSError as error:
                result["cacheWarning"] = "Unable to save check cache: " + str(error)
        return result


# 处理命令行选项并输出更新状态；手动更新失败时返回非零退出码。
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--automatic", action="store_true")
    parser.add_argument("--check", action="store_true", help="Download and validate the effective merge without changing source or check cache")
    parser.add_argument("--revision", help="Explicit immutable upstream commit (40 lowercase hex characters)")
    args = parser.parse_args()
    try:
        result = run(args)
    except (UpdateError, OSError) as error:
        if not args.automatic:
            print("School adapter update failed: " + str(error), file=sys.stderr)
            return 1
        result = {"status": "warning", "message": str(error) + "; retaining previous resources"}
    print(json.dumps(result, ensure_ascii=False), file=sys.stderr if result["status"] == "warning" else sys.stdout)
    return 0


if __name__ == "__main__":
    sys.exit(main())
