// 与 Android 界面解耦的更新安全策略，供归档校验与安装交接共用。
// 限制规范化 APK 路径、应用身份、递增版本、证书及架构，输出明确的权限交接状态。
package org.personal.campusplanner

import java.io.File

internal class AppUpdateFailure(val code: String) : Exception(code)

/** Platform-independent decisions shared by archive validation and the installer handoff. */
internal object AppUpdatePolicy {
    fun cacheApk(cacheDir: File, path: String): File {
        val cache = cacheDir.canonicalFile
        val root = File(cache, "app-updates").canonicalFile
        if (root.parentFile != cache) throw AppUpdateFailure("APP_UPDATE_PATH_INVALID")
        val file = File(path).canonicalFile
        if (!file.path.startsWith(root.path + File.separator) ||
            file.extension != "apk" || !file.isFile) throw AppUpdateFailure("APP_UPDATE_PATH_INVALID")
        return file
    }

    fun validate(
        installedPackage: String, archivePackage: String,
        installedVersion: Long, archiveVersion: Long, expectedVersion: Long,
        sdk: Int, minSdk: Int, installedSigners: Set<String>, archiveSigners: Set<String>,
        expectedAbi: String, supportedAbis: List<String>, archiveAbis: Set<String>
    ) {
        if (archivePackage != installedPackage) throw AppUpdateFailure("APP_UPDATE_PACKAGE_MISMATCH")
        if (archiveVersion != expectedVersion || archiveVersion <= installedVersion)
            throw AppUpdateFailure("APP_UPDATE_VERSION_MISMATCH")
        if (minSdk > sdk) throw AppUpdateFailure("APP_UPDATE_SDK_UNSUPPORTED")
        // Deliberately require the current signer set; certificate rotation is not guessed.
        if (installedSigners.isEmpty() || archiveSigners != installedSigners)
            throw AppUpdateFailure("APP_UPDATE_CERT_MISMATCH")
        if (expectedAbi !in supportedAbis || expectedAbi !in archiveAbis)
            throw AppUpdateFailure("APP_UPDATE_ABI_MISMATCH")
    }

    fun installStatus(canRequestInstalls: Boolean): String =
        if (canRequestInstalls) "installer-opened" else "permission-required"
}
