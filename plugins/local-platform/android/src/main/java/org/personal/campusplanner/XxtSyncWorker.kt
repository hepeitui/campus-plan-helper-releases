// 使用 WorkManager 执行获授权的学习通后台批次，并为未完成批次排入续办任务。
// 以工作区、授权及运行标识调用 JNI，取消时通知原生停止；周期与续办均受联网约束。
package org.personal.campusplanner

import android.content.Context
import androidx.work.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.NonCancellable
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.TimeUnit

// 使用应用级 Context 构造学习通后台同步任务，无需启动界面。
class XxtSyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context.applicationContext, params) {
    // 执行获授权的原生批次，未完成则安排续办，任务取消时通知原生停止。
    override suspend fun doWork(): Result {
        val workspace = inputData.getString("workspaceId") ?: return Result.failure()
        val grant = inputData.getString("grantId") ?: return Result.failure()
        try {
            val response = kotlinx.coroutines.suspendCancellableCoroutine<JSONObject> { continuation ->
                // 挂起等待期间若任务被取消，及时通知原生同步停止。
                continuation.invokeOnCancellation { XxtNativeBridge.nativeCancel(workspace, grant) }
                // 在后台线程运行原生批次，只向尚未取消的协程交回结果。
                java.util.concurrent.ForkJoinPool.commonPool().execute {
                    try {
                        val value = JSONObject(XxtNativeBridge.nativeRunBatch(applicationContext, workspace, grant, inputData.getString("runId") ?: UUID.randomUUID().toString()))
                        if (continuation.isActive) continuation.resumeWith(kotlin.Result.success(value))
                    } catch (error: Exception) { if (continuation.isActive) continuation.resumeWith(kotlin.Result.failure(error)) }
                }
            }
            if (response.optString("status") == "pending" && !isStopped) {
                XxtBackgroundScheduler.continueRun(applicationContext, workspace, grant, response.getString("run_id"))
            }
            return if (response.has("error")) Result.failure() else Result.success()
        } catch (cancelled: kotlinx.coroutines.CancellationException) {
            XxtNativeBridge.nativeCancel(workspace, grant)
            throw cancelled
        } catch (_: Exception) { return Result.failure() }
    }
}

object XxtBackgroundScheduler {
    // 为指定工作区和授权安排需联网的周期同步，间隔限制为 30 至 1440 分钟。
    @JvmStatic fun schedule(context: Context, workspaceId: String, grantId: String, minutes: Long) {
        require(minutes in 30..1440)
        val request = PeriodicWorkRequestBuilder<XxtSyncWorker>(minutes, TimeUnit.MINUTES)
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
            .setInputData(workDataOf("workspaceId" to workspaceId, "grantId" to grantId)).build()
        WorkManager.getInstance(context.applicationContext).enqueueUniquePeriodicWork("xxt-periodic", ExistingPeriodicWorkPolicy.UPDATE, request)
    }
    // 按工作区和授权把同一运行的后续批次串行加入联网队列。
    fun continueRun(context: Context, workspaceId: String, grantId: String, runId: String) {
        val request = OneTimeWorkRequestBuilder<XxtSyncWorker>()
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
            .setInputData(workDataOf("workspaceId" to workspaceId, "grantId" to grantId, "runId" to runId))
            .addTag("xxt-continuation").build()
        WorkManager.getInstance(context).enqueueUniqueWork("xxt-continuation:$workspaceId:$grantId", ExistingWorkPolicy.APPEND_OR_REPLACE, request)
    }
    // 撤销学习通周期同步和所有带续办标签的任务。
    @JvmStatic fun cancel(context: Context) {
        WorkManager.getInstance(context).cancelUniqueWork("xxt-periodic")
        WorkManager.getInstance(context).cancelAllWorkByTag("xxt-continuation")
    }
}
