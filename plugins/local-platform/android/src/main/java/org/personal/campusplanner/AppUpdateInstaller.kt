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

internal class AppUpdateInstaller(private val activity: Activity) {
    private val manager get() = activity.packageManager
    private val flags get() = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES
    @Suppress("DEPRECATION")
    private fun installed(): PackageInfo = manager.getPackageInfo(activity.packageName, flags)
    @Suppress("DEPRECATION")
    private fun version(info: PackageInfo): Long = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
    @Suppress("DEPRECATION")
    private fun signers(info: PackageInfo): Set<String> {
        val signatures = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners else info.signatures
        return signatures.orEmpty().map { signature ->
            MessageDigest.getInstance("SHA-256").digest(signature.toByteArray())
                .joinToString("") { "%02x".format(it.toInt() and 255) }
        }.toSet()
    }

    fun canRequestInstalls(): Boolean = try {
        Build.VERSION.SDK_INT < 26 || manager.canRequestPackageInstalls()
    } catch (_: SecurityException) {
        throw AppUpdateFailure("APP_UPDATE_INSTALL_PERMISSION_DENIED")
    }
    fun installationInfo(): JSObject {
        val info = installed()
        return JSObject().put("packageName", activity.packageName)
            .put("versionName", info.versionName ?: "")
            .put("versionCode", version(info)).put("sdkInt", Build.VERSION.SDK_INT)
            .put("supportedAbis", org.json.JSONArray(Build.SUPPORTED_ABIS.toList()))
            .put("canRequestInstalls", canRequestInstalls())
            .put("cacheDir", activity.cacheDir.canonicalPath)
    }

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

    fun openSettings() {
        val action = if (Build.VERSION.SDK_INT >= 26) Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
            else Settings.ACTION_APPLICATION_DETAILS_SETTINGS
        try { activity.startActivity(Intent(action, Uri.parse("package:${activity.packageName}"))) }
        catch (_: android.content.ActivityNotFoundException) { throw AppUpdateFailure("APP_UPDATE_SETTINGS_UNAVAILABLE") }
        catch (_: SecurityException) { throw AppUpdateFailure("APP_UPDATE_SETTINGS_UNAVAILABLE") }
    }
}
