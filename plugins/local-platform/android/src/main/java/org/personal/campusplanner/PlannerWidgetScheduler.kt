// 协调小组件周期刷新、手动刷新与业务变动触发的工作队列。
// 仅在存在小组件时调度，工作线程通过 JNI 读取快照后渲染；JNI 回调栈内只入队不读库。
package org.personal.campusplanner

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

object PlannerWidgetScheduler {
    private const val PERIODIC = "planner-widget-periodic"
    private const val REFRESH = "planner-widget-refresh"

    internal fun ids(context: Context, tasks: Boolean): IntArray =
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context,
            if (tasks) PlannerTasksWidgetProvider::class.java else PlannerCoursesWidgetProvider::class.java))

    internal fun hasWidgets(context: Context): Boolean = ids(context, false).isNotEmpty() || ids(context, true).isNotEmpty()

    /** JNI entry point: enqueue only; never enter native storage on this call stack. */
    @JvmStatic fun refresh(context: Context) {
        if (!hasWidgets(context)) return
        WorkManager.getInstance(context.applicationContext).enqueueUniqueWork(
            REFRESH, ExistingWorkPolicy.APPEND_OR_REPLACE,
            OneTimeWorkRequestBuilder<PlannerWidgetWorker>().build())
    }

    internal fun reconcile(context: Context) {
        val manager = WorkManager.getInstance(context.applicationContext)
        if (!hasWidgets(context)) {
            manager.cancelUniqueWork(PERIODIC)
            manager.cancelUniqueWork(REFRESH)
            return
        }
        manager.enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<PlannerWidgetTickWorker>(30, TimeUnit.MINUTES).build())
        refresh(context)
    }
}

/** Periodic triggers join the same serial queue as business changes and manual refresh. */
class PlannerWidgetTickWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        if (PlannerWidgetScheduler.hasWidgets(applicationContext)) PlannerWidgetScheduler.refresh(applicationContext)
        else PlannerWidgetScheduler.reconcile(applicationContext)
        return Result.success()
    }
}

class PlannerWidgetWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        if (!PlannerWidgetScheduler.hasWidgets(applicationContext)) return@withContext Result.success()
        val snapshot = try {
            PlannerWidgetSnapshot.parse(PlannerWidgetBridge.nativeSnapshot(applicationContext))
        } catch (_: Exception) {
            PlannerWidgetSnapshot.failure()
        } catch (_: LinkageError) {
            PlannerWidgetSnapshot.failure()
        }
        PlannerWidgetRenderer.updateAll(applicationContext, snapshot)
        Result.success()
    }
}
