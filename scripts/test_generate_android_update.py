# 验证 Android 更新清单生成的产物一致性与拒绝边界。
# 使用临时 APK 和合成签名格式覆盖摘要、版本、下载地址及签名身份，不代替客户端密码学验签。
import base64
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("android_update", Path(__file__).with_name("generate-android-update.py"))
u = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(u)


# 将测试样本的字节编码成签名文件格式使用的 ASCII Base64 文本。
def encoded(value):
    return base64.b64encode(value).decode("ascii")


# 构造带指定密钥标识的合成公钥，仅用于测试公钥格式和密钥标识。
def public_key(key_id=b"test-key"):
    return encoded(("untrusted comment: synthetic format fixture\n" + encoded(b"Ed" + key_id + b"p" * 32) + "\n").encode())


def signature(key_id=b"test-key"):
    # 样本只用于验证格式和密钥标识；客户端另有测试用已签名的字节做密码学验签。
    return encoded(("untrusted comment: synthetic format fixture\n" + encoded(b"ED" + key_id + b"s" * 64)
                    + "\ntrusted comment: synthetic fixture\n" + encoded(b"g" * 64) + "\n").encode())


class AndroidUpdateManifestTests(unittest.TestCase):
    # 为每个用例创建临时 APK 和签名，并准备相匹配的发布配置和 APK 元信息。
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.apk = self.root / "Campus Planner_0.1.2_arm64-release.apk"
        self.apk.write_bytes(b"APK fixture bytes")
        self.sig = Path(str(self.apk) + ".sig")
        self.sig.write_text(signature() + "\n", encoding="ascii")
        self.config = {"version": "0.1.2", "identifier": "org.personal.campusplanner", "plugins": {
            "updater": {"pubkey": public_key()}, "appUpdates": {
                "releasePageUrl": "https://github.com/example/app/releases/latest",
                "allowedDownloadHosts": ["github.com"]}}}
        self.release = {"tag_name": "v0.1.2", "draft": True, "prerelease": False,
                        "html_url": "https://github.com/example/app/releases/tag/v0.1.2",
                        "body": "学习通同步更新及github拉取更新"}
        self.badging = "package: name='org.personal.campusplanner' versionCode='1002' versionName='0.1.2'\nsdkVersion:'24'\nnative-code: 'arm64-v8a'\n"

    # 用当前测试数据生成指定版本的清单，供用例替换单项输入后重试。
    def generate(self):
        return u.generate(self.apk, self.sig, self.config, self.release, "v0.1.2", u.apk_metadata(self.badging))

    # 确认清单使用 APK 的实际字节计算大小和摘要，并原样保留签名文本。
    def test_manifest_uses_real_bytes_metadata_and_signature_without_double_encoding(self):
        manifest = json.loads(self.generate())
        artifact = manifest["platforms"]["android-aarch64"]
        self.assertEqual(manifest["versionCode"], 1002)
        self.assertEqual(manifest["notes"], self.release["body"])
        self.assertEqual(artifact["size"], len(self.apk.read_bytes()))
        self.assertEqual(artifact["sha256"], hashlib.sha256(self.apk.read_bytes()).hexdigest())
        self.assertEqual(artifact["signature"], self.sig.read_text().strip())
        self.assertEqual(artifact["url"], "https://github.com/example/app/releases/download/v0.1.2/Campus%20Planner_0.1.2_arm64-release.apk")
        self.apk.write_bytes(b"changed APK bytes")
        self.assertNotEqual(json.loads(self.generate())["platforms"]["android-aarch64"]["sha256"], artifact["sha256"])

    # 确认密钥标识不匹配或编码格式不合法的签名会被拒绝。
    def test_different_signing_identity_or_malformed_signature_is_rejected(self):
        for content in (signature(b"wrongkey"), encoded(b"invalid"), "not base64"):
            with self.subTest(content=content):
                self.sig.write_text(content, encoding="ascii")
                with self.assertRaises(ValueError):
                    self.generate()

    # 确认旧版本、不同包名、调试包、不支持的 ABI 和无效版本号均会被拒绝。
    def test_older_wrong_package_debug_or_unknown_abi_apk_is_rejected(self):
        for badging in (self.badging.replace("0.1.2", "0.1.1"),
                        self.badging.replace("org.personal.campusplanner", "org.other.app"),
                        self.badging + "application-debuggable\n",
                        self.badging.replace("arm64-v8a", "mips"),
                        self.badging.replace("versionCode='1002'", "versionCode='0'")):
            with self.subTest(badging=badging):
                with self.assertRaises(ValueError):
                    u.generate(self.apk, self.sig, self.config, self.release, "v0.1.2", u.apk_metadata(badging))

    # 确认发布必须是匹配的稳定版草稿，下载地址也必须来自获准的 HTTPS 发布页。
    def test_only_matching_stable_draft_and_allowed_https_download_urls_are_accepted(self):
        for override in ({"draft": False}, {"prerelease": True}, {"tag_name": "v0.1.1"}):
            with self.subTest(override=override):
                release = self.release | override
                with self.assertRaises(ValueError):
                    u.generate(self.apk, self.sig, self.config, release, "v0.1.2", u.apk_metadata(self.badging))
        for page in ("http://github.com/example/app/releases/latest",
                     "https://github.com.evil.test/example/app/releases/latest",
                     "https://token@github.com/example/app/releases/latest",
                     "https://github.com/example/app/releases/latest?token=secret",
                     "https://github.com/example/app/releases/tag/v0.1.2"):
            with self.subTest(page=page), patch.dict(self.config["plugins"]["appUpdates"], releasePageUrl=page):
                with self.assertRaises(ValueError):
                    self.generate()

    # 确认下载地址根据配置和版本标签生成，不受草稿展示链接影响。
    def test_draft_display_link_never_determines_the_published_download_url(self):
        self.release["html_url"] = "https://github.com/example/app/releases/tag/untagged-44c812eb78a2c8e6105f"
        url = json.loads(self.generate())["platforms"]["android-aarch64"]["url"]
        self.assertEqual(url, "https://github.com/example/app/releases/download/v0.1.2/Campus%20Planner_0.1.2_arm64-release.apk")
        self.release["html_url"] = "https://untrusted.test/irrelevant-display-link"
        self.assertEqual(json.loads(self.generate())["platforms"]["android-aarch64"]["url"], url)

    # 确认空 APK、超过文件大小限制的 APK 和使清单超限的发布说明均会被拒绝。
    def test_empty_oversized_apk_and_oversized_notes_are_rejected(self):
        with patch.object(u, "MAX_APK_SIZE", 4):
            with self.assertRaises(ValueError):
                self.generate()
        self.release["body"] = "更" * (64 * 1024)
        with self.assertRaises(ValueError):
            self.generate()
        self.release["body"] = ""
        self.apk.write_bytes(b"")
        with self.assertRaises(ValueError):
            self.generate()

    # 确认清单只列出 APK 内实际包含的架构。
    def test_unbuilt_architectures_are_not_invented(self):
        self.assertEqual(set(json.loads(self.generate())["platforms"]), {"android-aarch64"})
        self.badging = self.badging.replace("'arm64-v8a'", "'arm64-v8a' 'armeabi-v7a'")
        self.assertEqual(set(json.loads(self.generate())["platforms"]), {"android-aarch64", "android-armv7"})


if __name__ == "__main__":
    unittest.main()
