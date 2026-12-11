"""Build Android update metadata from an actual release APK and its Tauri signature."""
# 生成 Android 发布更新清单：读取 APK 元信息、真实文件摘要及 Tauri 签名，组装各 ABI 下载条目。
# 校验稳定版本、包名、签名身份与受信 HTTPS 发布地址；不将调试包或不匹配产物发布为更新。

import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import subprocess
from urllib.parse import quote, urlsplit, urlunsplit


ABI_KEYS = {
    "arm64-v8a": "android-aarch64",
    "armeabi-v7a": "android-armv7",
    "x86": "android-i686",
    "x86_64": "android-x86_64",
}
MAX_APK_SIZE = 256 * 1024 * 1024


# 从 aapt 输出提取包名、版本、最低 SDK 和 ABI，拒绝调试包及不支持的架构。
def apk_metadata(badging):
    package = re.search(r"^package: (.+)$", badging, re.MULTILINE)
    sdk = re.search(r"^sdkVersion:'(\d+)'$", badging, re.MULTILINE)
    native = re.search(r"^native-code: (.+)$", badging, re.MULTILINE)
    if not package or not sdk or not native:
        raise ValueError("APK metadata must include package, minimum SDK and native ABIs.")
    fields = dict(re.findall(r"(\w+)='([^']*)'", package[1]))
    try:
        code = int(fields["versionCode"])
        version = fields["versionName"]
        name = fields["name"]
    except (KeyError, ValueError) as error:
        raise ValueError("APK package/version metadata is invalid.") from error
    abis = re.findall(r"'([^']+)'", native[1])
    if code <= 0 or not abis or any(abi not in ABI_KEYS for abi in abis):
        raise ValueError("APK has an invalid version code or unsupported native ABI.")
    if "application-debuggable" in badging.splitlines():
        raise ValueError("Debug APKs must not be published as updates.")
    return {"package": name, "version": version, "versionCode": code,
            "minSdk": int(sdk[1]), "abis": list(dict.fromkeys(abis))}


# 校验 Tauri 签名的格式和签名密钥标识，返回签名原文；APK 验签由客户端完成。
def signature_text(path, public_key):
    # Tauri 的 .sig 文件本身就是 Base64 文本，不要再编码一次。
    if path.stat().st_size > 16 * 1024:
        raise ValueError("Updater signature is too large.")
    signature = path.read_text(encoding="ascii").strip()
    try:
        key_lines = base64.b64decode(public_key, validate=True).decode("utf-8").splitlines()
        lines = base64.b64decode(signature, validate=True).decode("utf-8").splitlines()
        key = base64.b64decode(key_lines[1], validate=True)
        signed = base64.b64decode(lines[1], validate=True)
        global_signature = base64.b64decode(lines[3], validate=True)
        valid = (len(key_lines) == 2 and key_lines[0].startswith("untrusted comment:")
                 and len(key) == 42 and key[:2] == b"Ed"
                 and len(lines) == 4 and lines[0].startswith("untrusted comment:")
                 and lines[2].startswith("trusted comment:")
                 and len(signed) == 74 and signed[:2] == b"ED"
                 and len(global_signature) == 64)
    except (ValueError, IndexError, UnicodeError, TypeError) as error:
        raise ValueError("Updater public key or Tauri signature encoding is invalid.") from error
    if not valid:
        raise ValueError("A prehashed Tauri minisign signature is required.")
    if key[2:10] != signed[2:10]:
        raise ValueError("APK updater signing identity does not match the embedded public key.")
    # 此签名由正式签名方生成；客户端会对整个 APK 做密码学验签。
    return signature


# 确认发布草稿对应目标稳定版本，再用获准的 HTTPS 发布页构造 APK 下载链接。
def release_download_url(release, tag, filename, release_page, allowed_hosts):
    if release.get("tag_name") != tag or release.get("draft") is not True or release.get("prerelease"):
        raise ValueError("Only the matching stable draft release can receive update metadata.")
    # 草稿的 html_url 使用不带标签的显示标识，不是发布后下载地址中的版本标签。
    url = urlsplit(release_page)
    suffix = "/releases/latest"
    if (url.scheme != "https" or url.hostname not in allowed_hosts or url.username or url.password
            or url.query or url.fragment or url.port not in (None, 443)
            or not url.path.endswith(suffix)):
        raise ValueError("Configured release page must use an allowed HTTPS host and end in /releases/latest.")
    path = url.path[:-len(suffix)] + "/releases/download/" + quote(tag, safe="") + "/" + quote(filename, safe="")
    return urlunsplit((url.scheme, url.netloc, path, "", ""))


# 核对 APK 与发布配置是否一致，按实际 ABI 生成包含文件大小、摘要和签名的更新清单。
def generate(apk, signature, config, release, tag, metadata):
    version = config["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version) or tag != "v" + version:
        raise ValueError("Release tag must match the configured stable version.")
    if metadata["package"] != config["identifier"] or metadata["version"] != version:
        raise ValueError("APK package/version does not match the application configuration.")
    if metadata["minSdk"] < 24:
        raise ValueError("Unexpected Android minimum SDK.")
    size = apk.stat().st_size
    if not 0 < size <= MAX_APK_SIZE or apk.suffix != ".apk":
        raise ValueError("Update APK must be nonempty, at most 256 MiB, and use the .apk extension.")
    plugins = config["plugins"]
    url = release_download_url(release, tag, apk.name, plugins["appUpdates"]["releasePageUrl"],
                               plugins["appUpdates"]["allowedDownloadHosts"])
    sig = signature_text(signature, plugins["updater"]["pubkey"])
    digest = hashlib.sha256()
    with apk.open("rb") as source:
        for chunk in iter(lambda: source.read(128 * 1024), b""):
            digest.update(chunk)
    artifact = {"url": url, "signature": sig, "sha256": digest.hexdigest(),
                "size": size, "minSdk": metadata["minSdk"]}
    notes = release.get("body") or ""
    if not isinstance(notes, str):
        raise ValueError("Release notes must be text.")
    manifest = {"schemaVersion": 1, "version": version, "versionCode": metadata["versionCode"],
                "notes": notes, "platforms": {ABI_KEYS[abi]: artifact for abi in metadata["abis"]}}
    encoded = json.dumps(manifest, ensure_ascii=False, indent=2) + "\n"
    if len(encoded.encode("utf-8")) > 64 * 1024:
        raise ValueError("Android update manifest exceeds the client metadata limit.")
    return encoded


# 读取命令行指定的发布资料，调用 aapt 检查 APK，并将生成的清单写入输出文件。
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--signature", type=Path)
    parser.add_argument("--aapt", type=Path, required=True)
    parser.add_argument("--config", type=Path, default=Path("src-tauri/tauri.conf.json"))
    parser.add_argument("--release-json", type=Path, required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    badging = subprocess.run([str(args.aapt), "dump", "badging", str(args.apk)],
                             check=True, capture_output=True, text=True, encoding="utf-8").stdout
    result = generate(args.apk, args.signature or Path(str(args.apk) + ".sig"),
                      json.loads(args.config.read_text(encoding="utf-8")),
                      json.loads(args.release_json.read_text(encoding="utf-8")),
                      args.tag, apk_metadata(badging))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(result, encoding="utf-8")
    print(f"Generated {args.output.name} from release APK metadata.")


if __name__ == "__main__":
    main()
