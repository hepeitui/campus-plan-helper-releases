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

    // 按课程或任务类型查询桌面上安装的小组件实例编号。
    internal fun ids(context: Context, tasks: Boolean): IntArray =
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context,
            if (tasks) PlannerTasksWidgetProvider::class.java else PlannerCoursesWidgetProvider::class.java))

    // 判断桌面是否至少放置了一个课程或任务小组件。
    internal fun hasWidgets(context: Context): Boolean = ids(context, false).isNotEmpty() || ids(context, true).isNotEmpty()

    /** JNI 入口只把任务加入队列，不在当前调用栈中访问原生存储。 */
    @JvmStatic fun refresh(context: Context) {
        if (!hasWidgets(context)) return
        WorkManager.getInstance(context.applicationContext).enqueueUniqueWork(
            REFRESH, ExistingWorkPolicy.APPEND_OR_REPLACE,
            OneTimeWorkRequestBuilder<PlannerWidgetWorker>().build())
    }

    // 有小组件时确保半小时定期任务并立即刷新，没有时撤销两类任务。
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

/** 定期触发的刷新与业务变更、手动刷新使用同一个串行队列。 */
class PlannerWidgetTickWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    // 到达周期触发点时把刷新加入队列；没有实例则清理调度。
    override suspend fun doWork(): Result {
        if (PlannerWidgetScheduler.hasWidgets(applicationContext)) PlannerWidgetScheduler.refresh(applicationContext)
        else PlannerWidgetScheduler.reconcile(applicationContext)
        return Result.success()
    }
}

// 将应用上下文和 Worker 参数交给 WorkManager 的实际渲染任务。
class PlannerWidgetWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    // 在 I/O 线程读取原生快照并更新小组件，读取失败时渲染错误状态。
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
