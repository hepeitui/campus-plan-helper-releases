// 接收课程与任务桌面小组件的生命周期、尺寸变化及手动刷新广播。
// 将事件统一交给调度器协调刷新和周期任务，本层不直接读取工作区或写入业务数据。
package org.personal.campusplanner

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle

abstract class PlannerWidgetProvider : AppWidgetProvider() {
    // 系统请求更新小组件时，重新协调定期任务和立即刷新。
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        PlannerWidgetScheduler.reconcile(context)
    }

    // 首个实例启用时，启动匹配当前桌面状态的刷新调度。
    override fun onEnabled(context: Context) { PlannerWidgetScheduler.reconcile(context) }
    // 某类小组件的最后一个实例停用后，按剩余实例调整调度。
    override fun onDisabled(context: Context) { PlannerWidgetScheduler.reconcile(context) }
    // 桌面删除实例后，重新检查是否仍需保留小组件任务。
    override fun onDeleted(context: Context, ids: IntArray) { PlannerWidgetScheduler.reconcile(context) }
    // 尺寸选项变化时请求刷新，按新的展示空间重排内容。
    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        PlannerWidgetScheduler.refresh(context)
    }

    // 保留系统默认广播处理，并响应小组件的手动刷新操作。
    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        if (intent.action == ACTION_REFRESH) PlannerWidgetScheduler.refresh(context)
    }

    companion object { const val ACTION_REFRESH = "org.personal.campusplanner.WIDGET_REFRESH" }
}

class PlannerCoursesWidgetProvider : PlannerWidgetProvider()
class PlannerTasksWidgetProvider : PlannerWidgetProvider()

class PlannerWidgetEventsReceiver : BroadcastReceiver() {
    // 收到系统事件时，按当前安装的小组件实例同步刷新任务。
    override fun onReceive(context: Context, intent: Intent) {
        PlannerWidgetScheduler.reconcile(context)
    }
}
