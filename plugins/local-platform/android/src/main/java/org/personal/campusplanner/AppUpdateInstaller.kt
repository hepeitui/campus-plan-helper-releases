// Android 更新安装适配：读取已安装应用与候选 APK 信息，校验后交给系统安装器。
// 比较版本、证书、SDK 与 ABI，并通过受限缓存 URI 分享；权限设置打开不等于安装成功。
package org.personal.campusplanner

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import app.tauri.plugin.JSObject
import java.io.File
import java.security.MessageDigest
import java.util.zip.ZipFile

// 使用当前 Activity 查询应用信息并启动系统安装界面。
internal class AppUpdateInstaller(private val activity: Activity) {
    // 取得当前应用用于查询已安装包和候选 APK 的包管理器。
    private val manager get() = activity.packageManager
    // 依据 Android 版本选择查询签名信息的标志。
    private val flags get() = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES
    // 读取当前已安装应用的包信息，并包含签名数据。
    @Suppress("DEPRECATION")
    private fun installed(): PackageInfo = manager.getPackageInfo(activity.packageName, flags)
    // 将新旧 Android API 返回的版本号统一为 Long。
    @Suppress("DEPRECATION")
    private fun version(info: PackageInfo): Long = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
    // 将 APK 签名证书整理为 SHA-256 指纹集合，供更新策略比较。
    @Suppress("DEPRECATION")
    private fun signers(info: PackageInfo): Set<String> {
        val signatures = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners else info.signatures
        return signatures.orEmpty().map { signature ->
            MessageDigest.getInstance("SHA-256").digest(signature.toByteArray())
                .joinToString("") { "%02x".format(it.toInt() and 255) }
        }.toSet()
    }

    // 查询应用是否可请求安装更新，旧系统不需要单独的安装授权。
    fun canRequestInstalls(): Boolean = try {
        Build.VERSION.SDK_INT < 26 || manager.canRequestPackageInstalls()
    } catch (_: SecurityException) {
        throw AppUpdateFailure("APP_UPDATE_INSTALL_PERMISSION_DENIED")
    }
    // 返回选择更新包所需的应用版本、设备架构、安装权限和缓存路径。
    fun installationInfo(): JSObject {
        val info = installed()
        return JSObject().put("packageName", activity.packageName)
            .put("versionName", info.versionName ?: "")
            .put("versionCode", version(info)).put("sdkInt", Build.VERSION.SDK_INT)
            .put("supportedAbis", org.json.JSONArray(Build.SUPPORTED_ABIS.toList()))
            .put("canRequestInstalls", canRequestInstalls())
            .put("cacheDir", activity.cacheDir.canonicalPath)
    }

    // 从受限缓存读取候选 APK 的元信息和所含架构，通过更新校验后返回文件。
    @Suppress("DEPRECATION")
    fun validate(path: String, expectedVersion: Long, expectedAbi: String): File {
        val file = AppUpdatePolicy.cacheApk(activity.cacheDir, path)
        val archive = manager.getPackageArchiveInfo(file.path, flags)
            ?: throw AppUpdateFailure("APP_UPDATE_ARCHIVE_INVALID")
        val current = installed()
        val abis = ZipFile(file).use { zip ->
            zip.entries().asSequence().filter { !it.isDirectory }.mapNotNull {
                val parts = it.name.split('/')
                if (parts.size == 3 && parts[0] == "lib" && parts[2].endsWith(".so")) parts[1] else null
            }.toSet()
        }
        val application = archive.applicationInfo ?: throw AppUpdateFailure("APP_UPDATE_ARCHIVE_INVALID")
        AppUpdatePolicy.validate(activity.packageName, archive.packageName,
            version(current), version(archive), expectedVersion,
            Build.VERSION.SDK_INT, application.minSdkVersion, signers(current), signers(archive),
            expectedAbi, Build.SUPPORTED_ABIS.toList(), abis)
        return file
    }

    // 校验更新包后检查安装权限，获准时用只读 URI 将文件交给系统安装器。
    fun install(path: String, expectedVersion: Long, expectedAbi: String): JSObject {
        val file = validate(path, expectedVersion, expectedAbi)
        if (!canRequestInstalls()) return JSObject().put("status", AppUpdatePolicy.installStatus(false))
        val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.app-updates", file)
        val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        intent.clipData = ClipData.newRawUri("应用更新", uri)
        try { activity.startActivity(intent) }
        catch (_: android.content.ActivityNotFoundException) { throw AppUpdateFailure("APP_UPDATE_INSTALLER_UNAVAILABLE") }
        catch (_: SecurityException) { throw AppUpdateFailure("APP_UPDATE_INSTALL_PERMISSION_DENIED") }
        return JSObject().put("status", AppUpdatePolicy.installStatus(true))
    }

    // 打开本应用的安装授权设置，旧系统则打开应用详情。
    fun openSettings() {
        val action = if (Build.VERSION.SDK_INT >= 26) Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
            else Settings.ACTION_APPLICATION_DETAILS_SETTINGS
        try { activity.startActivity(Intent(action, Uri.parse("package:${activity.packageName}"))) }
        catch (_: android.content.ActivityNotFoundException) { throw AppUpdateFailure("APP_UPDATE_SETTINGS_UNAVAILABLE") }
        catch (_: SecurityException) { throw AppUpdateFailure("APP_UPDATE_SETTINGS_UNAVAILABLE") }
    }
}
