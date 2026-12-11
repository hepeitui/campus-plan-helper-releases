// 回归 APK 更新策略的身份、版本、签名、SDK、ABI 与缓存路径安全边界。
// 使用合成元信息和临时文件隔离测试，同时验证安装权限状态不被误报为安装成功。
package org.personal.campusplanner

import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class AppUpdatePolicyTest {
    @get:Rule val temporary = TemporaryFolder()

    // 断言更新操作被拒绝，并核对策略返回的具体错误码。
    private fun rejects(code: String, operation: () -> Unit) {
        try { operation(); fail("Expected $code") }
        catch (error: AppUpdateFailure) { assertEquals(code, error.code) }
    }

    // 以兼容升级为默认样本，让单项测试只替换要验证的元信息。
    private fun validate(
        pkg: String = "org.example.app", installedVersion: Long = 4, version: Long = 5,
        expectedVersion: Long = 5, minSdk: Int = 24,
        installedCerts: Set<String> = setOf("certificate-a"), certs: Set<String> = setOf("certificate-a"),
        abi: String = "arm64-v8a", deviceAbis: List<String> = listOf("arm64-v8a", "armeabi-v7a"),
        archiveAbis: Set<String> = setOf("arm64-v8a")
    ) = AppUpdatePolicy.validate("org.example.app", pkg, installedVersion, version,
        expectedVersion, 26, minSdk, installedCerts, certs, abi, deviceAbis, archiveAbis)

    // 验证身份、签名和设备条件一致时接受版本递增的更新包。
    @Test fun acceptsCompatibleSignedUpgrade() { validate() }

    // 验证归档包名不是当前应用时拒绝更新。
    @Test fun rejectsOtherApplication() {
        rejects("APP_UPDATE_PACKAGE_MISMATCH") { validate(pkg = "org.other.app") }
    }

    // 验证版本相同、降级或与预期版本不符的包都被拒绝。
    @Test fun rejectsStaleOrUnexpectedVersion() {
        rejects("APP_UPDATE_VERSION_MISMATCH") { validate(version = 4, expectedVersion = 4) }
        rejects("APP_UPDATE_VERSION_MISMATCH") { validate(version = 3, expectedVersion = 3) }
        rejects("APP_UPDATE_VERSION_MISMATCH") { validate(version = 6) }
    }

    // 验证当前签名集合必须存在并与候选包完全一致。
    @Test fun rejectsDifferentOrMissingSigningIdentity() {
        rejects("APP_UPDATE_CERT_MISMATCH") { validate(certs = setOf("certificate-b")) }
        rejects("APP_UPDATE_CERT_MISMATCH") { validate(certs = emptySet()) }
        rejects("APP_UPDATE_CERT_MISMATCH") { validate(installedCerts = emptySet(), certs = emptySet()) }
        rejects("APP_UPDATE_CERT_MISMATCH") { validate(certs = setOf("certificate-a", "certificate-b")) }
    }

    // 验证设备 SDK 达不到要求，或设备与归档不共同支持目标架构时拒绝更新。
    @Test fun rejectsUnsupportedSdkAndAbi() {
        rejects("APP_UPDATE_SDK_UNSUPPORTED") { validate(minSdk = 27) }
        rejects("APP_UPDATE_ABI_MISMATCH") { validate(archiveAbis = setOf("armeabi-v7a")) }
        rejects("APP_UPDATE_ABI_MISMATCH") { validate(abi = "x86", archiveAbis = setOf("x86")) }
        rejects("APP_UPDATE_ABI_MISMATCH") { validate(archiveAbis = emptySet()) }
    }

    // 验证只接受更新缓存内真实存在的 APK，拒绝目录外文件和未完成下载。
    @Test fun restrictsFilesToCanonicalApkCacheChildren() {
        val cache = temporary.newFolder("cache")
        val updates = File(cache, "app-updates").also { it.mkdir() }
        val apk = File(updates, "update.apk").also { it.writeText("synthetic") }
        assertEquals(apk.canonicalFile, AppUpdatePolicy.cacheApk(cache, apk.path))
        val escaped = File(cache, "outside.apk").also { it.writeText("synthetic") }
        rejects("APP_UPDATE_PATH_INVALID") { AppUpdatePolicy.cacheApk(cache, File(updates, "../outside.apk").path) }
        rejects("APP_UPDATE_PATH_INVALID") { AppUpdatePolicy.cacheApk(cache, escaped.path) }
        val sibling = File(cache, "app-updates-other").also { it.mkdir() }
        val siblingApk = File(sibling, "update.apk").also { it.writeText("synthetic") }
        rejects("APP_UPDATE_PATH_INVALID") { AppUpdatePolicy.cacheApk(cache, siblingApk.path) }
        val partial = File(updates, "update.apk.part").also { it.writeText("synthetic") }
        rejects("APP_UPDATE_PATH_INVALID") { AppUpdatePolicy.cacheApk(cache, partial.path) }
        rejects("APP_UPDATE_PATH_INVALID") { AppUpdatePolicy.cacheApk(cache, File(updates, "missing.apk").path) }
    }

    // 验证未授权时提示用户操作，已授权时也只报告打开了安装器。
    @Test fun permissionGateRequiresUserActionWithoutClaimingInstallationSuccess() {
        assertEquals("permission-required", AppUpdatePolicy.installStatus(false))
        assertEquals("installer-opened", AppUpdatePolicy.installStatus(true))
    }
}
