// 将原生 JSON 快照解析为课程与任务小组件的 RemoteViews。
// 按宿主可用高度组织条目，配置打开应用和刷新操作，并显示读取失败状态。
package org.personal.campusplanner

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.view.View
import android.widget.RemoteViews
import org.json.JSONArray
import org.json.JSONObject
import org.personal.campusplanner.localplatform.R

internal data class PlannerWidgetItem(val title: String, val detail: String)
internal data class PlannerWidgetSnapshot(
    val date: String = "", val weekStart: String = "", val weekEnd: String = "",
    val updatedAt: String = "", val courses: List<PlannerWidgetItem> = emptyList(),
    val todayTasks: List<PlannerWidgetItem> = emptyList(), val weekTasks: List<PlannerWidgetItem> = emptyList(),
    val error: Boolean = false
) {
    companion object {
        fun failure() = PlannerWidgetSnapshot(error = true)
        fun parse(raw: String): PlannerWidgetSnapshot {
            val json = JSONObject(raw)
            if (json.has("error")) return failure()
            fun items(array: JSONArray): List<PlannerWidgetItem> = List(array.length()) { index ->
                val item = array.getJSONObject(index)
                item.getString("id")
                PlannerWidgetItem(item.getString("title"), item.getString("detail"))
            }
            return PlannerWidgetSnapshot(json.getString("date"), json.getString("weekStart"),
                json.getString("weekEnd"), json.getString("updatedAt"), items(json.getJSONArray("courses")),
                items(json.getJSONArray("todayTasks")), items(json.getJSONArray("weekTasks")))
        }
    }
}

internal object PlannerWidgetRenderer {
    fun updateAll(context: Context, snapshot: PlannerWidgetSnapshot) {
        val manager = AppWidgetManager.getInstance(context)
        for (tasks in listOf(false, true)) {
            for (id in PlannerWidgetScheduler.ids(context, tasks)) {
                val options = manager.getAppWidgetOptions(id)
                // Use the smaller supported height so both launcher orientations remain readable.
                val height = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, if (tasks) 320 else 240)
                manager.updateAppWidget(id, render(context, id, tasks, height, snapshot))
            }
        }
    }

    internal fun render(context: Context, id: Int, tasks: Boolean, height: Int, snapshot: PlannerWidgetSnapshot): RemoteViews {
        val views = RemoteViews(context.packageName, R.layout.planner_widget)
        views.setTextViewText(R.id.widget_title, if (tasks) "任务" else "今日课程与日程")
        val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)
        if (launch != null) {
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            views.setOnClickPendingIntent(R.id.widget_root, PendingIntent.getActivity(context, id, launch,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
        }
        val refresh = Intent(context, if (tasks) PlannerTasksWidgetProvider::class.java else PlannerCoursesWidgetProvider::class.java)
            .setAction(PlannerWidgetProvider.ACTION_REFRESH)
        views.setOnClickPendingIntent(R.id.widget_refresh, PendingIntent.getBroadcast(context, id, refresh,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
        views.removeAllViews(R.id.widget_content)
        fun text(value: String, secondary: Boolean = false) {
            val row = RemoteViews(context.packageName, if (secondary) R.layout.planner_widget_caption else R.layout.planner_widget_section)
            row.setTextViewText(R.id.widget_text, value)
            views.addView(R.id.widget_content, row)
        }
        fun section(label: String, entries: List<PlannerWidgetItem>, capacity: Int, empty: String) {
            text("${entries.size} 项 · $label")
            if (entries.isEmpty()) text(empty, true)
            for (entry in entries.take(capacity)) {
                val row = RemoteViews(context.packageName, R.layout.planner_widget_row)
                row.setTextViewText(R.id.widget_row_title, entry.title)
                row.setTextViewText(R.id.widget_row_detail, entry.detail)
                views.addView(R.id.widget_content, row)
            }
            if (entries.size > capacity) text("另 ${entries.size - capacity} 项，打开应用查看", true)
        }
        if (snapshot.error) {
            text("暂时无法读取日程")
            text("请先打开学程完成初始化，或点击刷新重试。此状态不代表没有课程或任务。", true)
            views.setTextViewText(R.id.widget_footer, "尚未更新 · 点击打开学程")
        } else {
            val readableHeight = (height / context.resources.configuration.fontScale.coerceAtLeast(1f)).toInt()
            if (tasks) {
                val capacity = ((readableHeight - 200) / 44 / 2).coerceIn(0, 8)
                section("今日 · ${snapshot.date}", snapshot.todayTasks, capacity, "今日暂无已安排的未完成任务")
                section("本周 · ${snapshot.weekStart.takeLast(5)}—${snapshot.weekEnd.takeLast(5)}", snapshot.weekTasks, capacity, "本周暂无已安排的未完成任务")
            } else {
                val capacity = ((readableHeight - 150) / 44).coerceIn(0, 16)
                section(snapshot.date, snapshot.courses, capacity, "今日没有课程或日程")
            }
            views.setTextViewText(R.id.widget_footer, "更新 ${snapshot.updatedAt.replace('T', ' ')}\n点击打开学程 · 以应用内最新安排为准")
        }
        views.setViewVisibility(R.id.widget_refresh, View.VISIBLE)
        return views
    }
}
