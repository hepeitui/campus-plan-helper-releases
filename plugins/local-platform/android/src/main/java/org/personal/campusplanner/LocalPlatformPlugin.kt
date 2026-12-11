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

/** 身份 API 仅供原生代码调用。这里不注册远程 WebView 或教务桥接。 */
// 使用宿主 Activity 访问本机存储和系统界面。
@TauriPlugin
class LocalPlatformPlugin(private val activity: Activity) : Plugin(activity) {
    private val storage by lazy { NativeStorage(activity) }
    private val appUpdates by lazy { AppUpdateInstaller(activity) }

    // 将更新操作的策略错误转换为命令拒绝，其他异常使用归档错误码。
    private fun updateCommand(invoke: Invoke, operation: () -> Unit) {
        try { operation() }
        catch (error: AppUpdateFailure) { invoke.reject(error.code) }
        catch (_: Exception) { invoke.reject("APP_UPDATE_ARCHIVE_INVALID") }
    }

    // 向主界面提供检查更新所需的本机安装信息。
    @Command
    fun appUpdateInstallationInfo(invoke: Invoke) = updateCommand(invoke) {
        invoke.resolve(appUpdates.installationInfo())
    }

    // 校验指定 APK 与预期版本和架构是否匹配，不启动安装器。
    @Command
    fun validateAppUpdate(invoke: Invoke) = updateCommand(invoke) {
        val args = invoke.parseArgs(AppUpdateArgs::class.java)
        appUpdates.validate(args.path, args.expectedVersionCode, args.expectedAbi)
        invoke.resolve()
    }

    // 提交指定 APK 给系统安装流程，并返回当前交接状态。
    @Command
    fun installAppUpdate(invoke: Invoke) = updateCommand(invoke) {
        val args = invoke.parseArgs(AppUpdateArgs::class.java)
        invoke.resolve(appUpdates.install(args.path, args.expectedVersionCode, args.expectedAbi))
    }

    // 从主界面打开更新安装授权设置，不代用户授予权限。
    @Command
    fun openAppUpdateInstallSettings(invoke: Invoke) = updateCommand(invoke) {
        appUpdates.openSettings()
        invoke.resolve()
    }

    // 在 Android 13 及以上发起学习通通知授权请求，不等待用户选择。
    @Command
    fun requestXxtNotifications(invoke: Invoke) {
        if (android.os.Build.VERSION.SDK_INT >= 33) activity.requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 7301)
        invoke.resolve()
    }
    // 按指定用途打开本应用的通知、后台管理或精确闹钟设置。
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

    // 解析学校入口和适配参数，打开独立教务窗口。
    @Command
    fun openSchool(invoke: Invoke) {
        try { schoolImport.open(invoke, invoke.parseArgs(SchoolOpenArgs::class.java)) }
        catch (_: Exception) { invoke.reject("SCHOOL_FORMAT_UNSUPPORTED") }
    }

    // 关闭当前教务会话并取消未完成的候选读取。
    @Command
    fun closeSchool(invoke: Invoke) { schoolImport.close(invoke) }

    // 将现有教务窗口重新导航到学校入口。
    @Command
    fun navigateSchool(invoke: Invoke) { schoolImport.navigate(invoke) }

    // 请求从当前教务页面读取待预览的课表候选。
    @Command
    fun captureSchool(invoke: Invoke) {
        schoolImport.capture(invoke)
    }

    // 初始化原生后台接口后，将应用私有数据根目录返回给主应用。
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

    // 读取指定工作区的本机身份，必要时允许创建。
    @Command
    fun getWorkspaceIdentity(invoke: Invoke) {
        try { invoke.resolve(JSObject(storage.identity(invoke.parseArgs(WorkspaceIdentityArgs::class.java).workspaceId, true, true))) }
        catch (_: Exception) { invoke.reject("SECURE_IDENTITY_UNAVAILABLE") }
    }
    // 复用本机存储管理器提供的私有根目录。
    private fun privateRoot(): File = storage.privateRoot()
    // 确保目标目录已经存在，无法建立时终止文件操作。
    private fun requireDirectory(directory: File) { check(directory.isDirectory || directory.mkdirs()) }
    // 将命令传入的字节值校验后写入加密存储，并清理临时字节数组。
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
    // 读取指定凭据并返回无符号字节，条目不存在时返回空值。
    @Command
    fun vaultLoad(invoke: Invoke) {
        try {
            val bytes = storage.load(invoke.parseArgs(VaultArgs::class.java).key)
            try { invoke.resolve(JSObject().put("bytes", bytes?.let { org.json.JSONArray(it.map { b -> b.toInt() and 255 }) } ?: JSONObject.NULL)) }
            finally { bytes?.fill(0) }
        } catch (_: Exception) { invoke.reject("SECURE_STORAGE_UNAVAILABLE") }
    }
    // 从加密存储中删除指定凭据。
    @Command
    fun vaultRemove(invoke: Invoke) {
        try { storage.remove(invoke.parseArgs(VaultArgs::class.java).key); invoke.resolve() }
        catch (_: Exception) { invoke.reject("SECURE_STORAGE_UNAVAILABLE") }
    }

    // 建立并返回用于备份导入和导出的私有暂存目录。
    private fun staging(): File = File(privateRoot(), "backup-staging").also { requireDirectory(it) }.canonicalFile
    // 检查待导出备份的名称、暂存位置、大小和摘要，再返回源文件。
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

    // 将课表分享数据转为 UTF-8 字节，并限制格式版本、字段和条目数量。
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

    // 校验待分享课表后打开系统文件选择器，让用户指定保存位置。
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

    // 将课表写入用户选定的文档，回读核对长度和摘要后报告保存结果。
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

    // 确认备份暂存文件可导出后，请用户通过系统界面指定目标文档。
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

    // 再次验证暂存备份并写入目标文档，回读核对后才报告保存成功。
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

    // 打开系统文档选择器，让用户选取要导入的备份。
    @Command
    fun openBackup(invoke: Invoke) {
        try {
            val intent = android.content.Intent(android.content.Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(android.content.Intent.CATEGORY_OPENABLE).setType("*/*")
            startActivityForResult(invoke, intent, "openBackupResult")
        } catch (_: Exception) { invoke.reject("BACKUP_FILE_ERROR") }
    }

    // 将选中的备份限量复制到私有暂存目录，失败时删除残留文件。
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
