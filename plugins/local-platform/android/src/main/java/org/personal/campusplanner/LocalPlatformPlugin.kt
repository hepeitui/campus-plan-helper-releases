// Tauri Android 本地命令入口，解析参数并协调私有存储、教务窗口、更新安装及系统授权。
// 敏感身份与凭据由原生实现管理，远程教务页面不注册特权 IPC；平台失败通过命令拒绝返回。
package org.personal.campusplanner

import android.app.Activity
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.JSObject
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class XxtArgs {
    var target: String = ""
}

@InvokeArg
class WorkspaceIdentityArgs {
    lateinit var workspaceId: String
}

@InvokeArg
class VaultArgs {
    lateinit var key: String
    var bytes: IntArray = intArrayOf()
}
@InvokeArg
class BackupSaveArgs {
    lateinit var name: String
    lateinit var path: String
    lateinit var hash: String
}

@InvokeArg
class CalendarSaveArgs {
    lateinit var payload: String
}

@InvokeArg
class SchoolOpenArgs {
    lateinit var schoolKey: String
    var entryUrl: String? = null
    var protocol: String? = null
    var adapterId: String? = null
    var adapterScript: String? = null
    lateinit var hostScript: String
}

@InvokeArg
class AppUpdateArgs {
    lateinit var path: String
    var expectedVersionCode: Long = 0
    lateinit var expectedAbi: String
}

/** Native-only identity API. No remote WebView or school bridge is registered here. */
@TauriPlugin
class LocalPlatformPlugin(private val activity: Activity) : Plugin(activity) {
    private val storage by lazy { NativeStorage(activity) }
    private val appUpdates by lazy { AppUpdateInstaller(activity) }

    private fun updateCommand(invoke: Invoke, operation: () -> Unit) {
        try { operation() }
        catch (error: AppUpdateFailure) { invoke.reject(error.code) }
        catch (_: Exception) { invoke.reject("APP_UPDATE_ARCHIVE_INVALID") }
    }

    @Command
    fun appUpdateInstallationInfo(invoke: Invoke) = updateCommand(invoke) {
        invoke.resolve(appUpdates.installationInfo())
    }

    @Command
    fun validateAppUpdate(invoke: Invoke) = updateCommand(invoke) {
        val args = invoke.parseArgs(AppUpdateArgs::class.java)
        appUpdates.validate(args.path, args.expectedVersionCode, args.expectedAbi)
        invoke.resolve()
    }

    @Command
    fun installAppUpdate(invoke: Invoke) = updateCommand(invoke) {
        val args = invoke.parseArgs(AppUpdateArgs::class.java)
        invoke.resolve(appUpdates.install(args.path, args.expectedVersionCode, args.expectedAbi))
    }

    @Command
    fun openAppUpdateInstallSettings(invoke: Invoke) = updateCommand(invoke) {
        appUpdates.openSettings()
        invoke.resolve()
    }

    @Command
    fun requestXxtNotifications(invoke: Invoke) {
        if (android.os.Build.VERSION.SDK_INT >= 33) activity.requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 7301)
        invoke.resolve()
    }
    @Command
    fun openXxtSettings(invoke: Invoke) {
        try {
            val target=invoke.parseArgs(XxtArgs::class.java).target
            val action=when(target) { "notifications" -> android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS; "battery" -> android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS; "exact_alarm" -> if(android.os.Build.VERSION.SDK_INT >= 31) android.provider.Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM else android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS; else -> error("Invalid target") }
            val intent=android.content.Intent(action)
            if(target=="notifications") intent.putExtra(android.provider.Settings.EXTRA_APP_PACKAGE,activity.packageName)
            else intent.data=android.net.Uri.parse("package:${activity.packageName}")
            activity.startActivity(intent); invoke.resolve()
        } catch (_: Exception) { invoke.reject("XXT_SETTINGS_UNAVAILABLE") }
    }

    private val schoolImport by lazy { SchoolImportPlugin(activity) }

    @Command
    fun openSchool(invoke: Invoke) {
        try { schoolImport.open(invoke, invoke.parseArgs(SchoolOpenArgs::class.java)) }
        catch (_: Exception) { invoke.reject("SCHOOL_FORMAT_UNSUPPORTED") }
    }

    @Command
    fun closeSchool(invoke: Invoke) { schoolImport.close(invoke) }

    @Command
    fun navigateSchool(invoke: Invoke) { schoolImport.navigate(invoke) }

    @Command
    fun captureSchool(invoke: Invoke) {
        schoolImport.capture(invoke)
    }

    @Command
    fun getPrivateRoot(invoke: Invoke) {
        try {
            val initialized = JSONObject(XxtNativeBridge.nativeInitialize(activity.applicationContext))
            check(!initialized.has("error"))
            invoke.resolve(JSObject().put("path", privateRoot().absolutePath))
        } catch (_: Exception) {
            invoke.reject("PRIVATE_STORAGE_UNAVAILABLE")
        }
    }

    @Command
    fun getWorkspaceIdentity(invoke: Invoke) {
        try { invoke.resolve(JSObject(storage.identity(invoke.parseArgs(WorkspaceIdentityArgs::class.java).workspaceId, true, true))) }
        catch (_: Exception) { invoke.reject("SECURE_IDENTITY_UNAVAILABLE") }
    }
    private fun privateRoot(): File = storage.privateRoot()
    private fun requireDirectory(directory: File) { check(directory.isDirectory || directory.mkdirs()) }
    @Command
    fun vaultStore(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(VaultArgs::class.java)
            require(args.bytes.all { it in 0..255 })
            val bytes = ByteArray(args.bytes.size) { args.bytes[it].toByte() }
            try { storage.store(args.key, bytes) } finally { bytes.fill(0); args.bytes.fill(0) }
            invoke.resolve()
        } catch (_: Exception) { invoke.reject("SECURE_STORAGE_UNAVAILABLE") }
    }
    @Command
    fun vaultLoad(invoke: Invoke) {
        try {
            val bytes = storage.load(invoke.parseArgs(VaultArgs::class.java).key)
            try { invoke.resolve(JSObject().put("bytes", bytes?.let { org.json.JSONArray(it.map { b -> b.toInt() and 255 }) } ?: JSONObject.NULL)) }
            finally { bytes?.fill(0) }
        } catch (_: Exception) { invoke.reject("SECURE_STORAGE_UNAVAILABLE") }
    }
    @Command
    fun vaultRemove(invoke: Invoke) {
        try { storage.remove(invoke.parseArgs(VaultArgs::class.java).key); invoke.resolve() }
        catch (_: Exception) { invoke.reject("SECURE_STORAGE_UNAVAILABLE") }
    }

    private fun staging(): File = File(privateRoot(), "backup-staging").also { requireDirectory(it) }.canonicalFile
    private fun verifiedStage(args: BackupSaveArgs): File {
        require(Regex("[0-9a-f-]{36}-[0-9]{8}T[0-9]{6}Z\\.cplbackup").matches(args.name))
        val file = File(args.path).canonicalFile
        require(file.parentFile == staging() && file.isFile && file.length() <= 64L * 1024 * 1024 + 16396)
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(32768)
            while (true) { val count = input.read(buffer); if (count < 0) break; digest.update(buffer, 0, count) }
        }
        require(digest.digest().joinToString("") { "%02x".format(it.toInt() and 255) } == args.hash)
        return file
    }

    private fun calendarBytes(invoke: Invoke): ByteArray {
        val payload = invoke.parseArgs(CalendarSaveArgs::class.java).payload
        val bytes = payload.toByteArray(Charsets.UTF_8)
        require(bytes.size <= 4 * 1024 * 1024)
        val json = JSONObject(payload)
        require(json.getString("type") == "campus-planner.calendar-share" && json.getInt("version") == 1)
        val allowed = setOf("type", "version", "workspaceId", "createdAt", "semesters", "courses", "exceptions")
        require(json.keys().asSequence().all { it in allowed })
        for (key in listOf("semesters", "courses", "exceptions")) require(json.getJSONArray(key).length() <= 10000)
        return bytes
    }

    @Command
    fun saveCalendar(invoke: Invoke) {
        try {
            calendarBytes(invoke)
            val intent = android.content.Intent(android.content.Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(android.content.Intent.CATEGORY_OPENABLE)
                .setType("application/json").putExtra(android.content.Intent.EXTRA_TITLE, "campus-planner-calendar.json")
            startActivityForResult(invoke, intent, "saveCalendarResult")
        } catch (_: Exception) { invoke.reject("TIMETABLE_FILE_ERROR") }
    }

    @app.tauri.annotation.ActivityCallback
    fun saveCalendarResult(invoke: Invoke, resultCode: Int, data: android.content.Intent?) {
        if (resultCode == Activity.RESULT_CANCELED) { invoke.resolve(JSObject().put("saved", false)); return }
        try {
            require(resultCode == Activity.RESULT_OK)
            val uri = data?.data ?: error("Missing document")
            require(uri.scheme == "content")
            val bytes = calendarBytes(invoke)
            activity.contentResolver.openOutputStream(uri, "wt")!!.use { output -> output.write(bytes); output.flush() }
            val digest = java.security.MessageDigest.getInstance("SHA-256")
            activity.contentResolver.openInputStream(uri)!!.use { input ->
                val buffer = ByteArray(32768); var total = 0
                while (true) { val n = input.read(buffer); if (n < 0) break; total += n; require(total <= bytes.size); digest.update(buffer, 0, n) }
                require(total == bytes.size)
            }
            require(digest.digest().contentEquals(java.security.MessageDigest.getInstance("SHA-256").digest(bytes)))
            invoke.resolve(JSObject().put("saved", true))
        } catch (_: Exception) { invoke.reject("TIMETABLE_FILE_ERROR") }
    }

    @Command
    fun saveBackup(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(BackupSaveArgs::class.java)
            verifiedStage(args)
            val intent = android.content.Intent(android.content.Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(android.content.Intent.CATEGORY_OPENABLE)
                .setType("application/octet-stream").putExtra(android.content.Intent.EXTRA_TITLE, args.name)
            startActivityForResult(invoke, intent, "saveBackupResult")
        } catch (_: Exception) { invoke.reject("BACKUP_FILE_ERROR") }
    }

    @app.tauri.annotation.ActivityCallback
    fun saveBackupResult(invoke: Invoke, resultCode: Int, data: android.content.Intent?) {
        if (resultCode == Activity.RESULT_CANCELED) { invoke.resolve(JSObject().put("saved", false)); return }
        try {
            require(resultCode == Activity.RESULT_OK)
            val uri = data?.data ?: error("Missing document")
            require(uri.scheme == "content")
            val args = invoke.parseArgs(BackupSaveArgs::class.java)
            val file = verifiedStage(args)
            activity.contentResolver.openOutputStream(uri, "wt")!!.use { output ->
                file.inputStream().use { it.copyTo(output, 32768) }; output.flush()
            }
            val digest = java.security.MessageDigest.getInstance("SHA-256")
            activity.contentResolver.openInputStream(uri)!!.use { input ->
                val buffer = ByteArray(32768); var total = 0L
                while (true) { val n = input.read(buffer); if (n < 0) break; total += n; require(total <= file.length()); digest.update(buffer, 0, n) }
                require(total == file.length())
            }
            require(digest.digest().joinToString("") { "%02x".format(it.toInt() and 255) } == args.hash)
            invoke.resolve(JSObject().put("saved", true))
        } catch (_: Exception) { invoke.reject("BACKUP_FILE_ERROR") }
    }

    @Command
    fun openBackup(invoke: Invoke) {
        try {
            val intent = android.content.Intent(android.content.Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(android.content.Intent.CATEGORY_OPENABLE).setType("*/*")
            startActivityForResult(invoke, intent, "openBackupResult")
        } catch (_: Exception) { invoke.reject("BACKUP_FILE_ERROR") }
    }

    @app.tauri.annotation.ActivityCallback
    fun openBackupResult(invoke: Invoke, resultCode: Int, data: android.content.Intent?) {
        if (resultCode == Activity.RESULT_CANCELED) { invoke.resolve(JSObject().put("path", JSONObject.NULL)); return }
        var file: File? = null
        try {
            require(resultCode == Activity.RESULT_OK)
            val uri = data?.data ?: error("Missing document")
            require(uri.scheme == "content")
            val stagedFile = File(staging(), UUID.randomUUID().toString() + ".tmp")
            file = stagedFile
            activity.contentResolver.openInputStream(uri)!!.use { input ->
                java.io.FileOutputStream(stagedFile).use { output ->
                    val buffer = ByteArray(32768); var total = 0L
                    while (true) { val n = input.read(buffer); if (n < 0) break; total += n; require(total <= 64L * 1024 * 1024 + 16396); output.write(buffer, 0, n) }
                    output.fd.sync()
                }
            }
            invoke.resolve(JSObject().put("path", stagedFile.absolutePath))
        } catch (_: Exception) { file?.delete(); invoke.reject("BACKUP_FILE_ERROR") }
    }
}
