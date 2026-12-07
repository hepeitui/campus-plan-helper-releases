// 接收内部提醒与系统时间、重启等广播，驱动原生提醒触发或重新核对。
// 检查用户解锁和内部 URI，异步处理并按期限释放广播；超时或异常转交 WorkManager 续办。
package org.personal.campusplanner

import android.content.*
import android.os.UserManager
import androidx.work.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class XxtReminderDeliveryWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context.applicationContext, params) {
    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        if (!applicationContext.getSystemService(UserManager::class.java).isUserUnlocked) return@withContext Result.retry()
        try {
            val workspace = inputData.getString("workspaceId")
            val result = if (workspace == null) XxtNativeBridge.nativeReconcile(applicationContext) else XxtNativeBridge.nativeFire(applicationContext, workspace, "")
            if (org.json.JSONObject(result).has("error")) Result.failure() else Result.success()
        } catch (_: Exception) { Result.failure() }
    }
}
class XxtReminderReceiver : BroadcastReceiver() {
    companion object {
        private val executor = Executors.newCachedThreadPool()
        private val deadlines = Executors.newSingleThreadScheduledExecutor()
        private val systemActions = setOf(Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED, Intent.ACTION_USER_UNLOCKED, Intent.ACTION_TIME_CHANGED, Intent.ACTION_TIMEZONE_CHANGED, "android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED")
        private fun continuation(context: Context, workspace: String?) {
            val request = OneTimeWorkRequestBuilder<XxtReminderDeliveryWorker>().setInputData(workDataOf("workspaceId" to workspace)).build()
            WorkManager.getInstance(context).enqueueUniqueWork("xxt-reminder-delivery:${workspace ?: "current"}", ExistingWorkPolicy.KEEP, request)
        }
    }
    override fun onReceive(context: Context, intent: Intent) {
        val internal = intent.action == XxtReminderScheduler.ACTION
        if (!internal && intent.action !in systemActions) return
        if (internal && (intent.data?.scheme != "campus-planner" || intent.data?.host != "xxt-reminder")) return
        if (!context.getSystemService(UserManager::class.java).isUserUnlocked) return
        val workspace = if (internal) intent.data?.lastPathSegment ?: return else null
        val pending = goAsync(); val finished = AtomicBoolean(false)
        fun finish() { if (finished.compareAndSet(false,true)) pending.finish() }
        val timeout = deadlines.schedule({ try { continuation(context.applicationContext, workspace) } finally { finish() } }, 8, TimeUnit.SECONDS)
        executor.execute {
            try {
                if (workspace == null) XxtNativeBridge.nativeReconcile(context.applicationContext)
                else XxtNativeBridge.nativeFire(context.applicationContext, workspace, "")
            } catch (_: Exception) { continuation(context.applicationContext, workspace) }
            finally { timeout.cancel(false); finish() }
        }
    }
}
