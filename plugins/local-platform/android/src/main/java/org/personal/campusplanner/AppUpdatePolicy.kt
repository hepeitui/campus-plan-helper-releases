// 与 Android 界面解耦的更新安全策略，供归档校验与安装交接共用。
// 限制规范化 APK 路径、应用身份、递增版本、证书及架构，输出明确的权限交接状态。
package org.personal.campusplanner

import java.io.File

// 用稳定错误码表示更新策略拒绝的原因。
internal class AppUpdateFailure(val code: String) : Exception(code)

/** 与平台无关的更新策略，供归档校验和系统安装器交接共用。 */
internal object AppUpdatePolicy {
    // 只接受规范化后仍位于更新缓存子目录中的现有 APK 文件。
    fun cacheApk(cacheDir: File, path: String): File {
        val cache = cacheDir.canonicalFile
        val root = File(cache, "app-updates").canonicalFile
        if (root.parentFile != cache) throw AppUpdateFailure("APP_UPDATE_PATH_INVALID")
        val file = File(path).canonicalFile
        if (!file.path.startsWith(root.path + File.separator) ||
            file.extension != "apk" || !file.isFile) throw AppUpdateFailure("APP_UPDATE_PATH_INVALID")
        return file
    }

    // 按包名、递增版本、最低 SDK、当前签名和目标架构判断候选包能否用于更新。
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
        // 明确要求使用当前签名者集合，不猜测证书是否已轮换。
        if (installedSigners.isEmpty() || archiveSigners != installedSigners)
            throw AppUpdateFailure("APP_UPDATE_CERT_MISMATCH")
        if (expectedAbi !in supportedAbis || expectedAbi !in archiveAbis)
            throw AppUpdateFailure("APP_UPDATE_ABI_MISMATCH")
    }

    // 区分尚需授权与已打开安装器，不把后者当作安装成功。
    fun installStatus(canRequestInstalls: Boolean): String =
        if (canRequestInstalls) "installer-opened" else "permission-required"
}
