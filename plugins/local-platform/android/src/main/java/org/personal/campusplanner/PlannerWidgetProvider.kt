package org.personal.campusplanner

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle

abstract class PlannerWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        PlannerWidgetScheduler.reconcile(context)
    }

    override fun onEnabled(context: Context) { PlannerWidgetScheduler.reconcile(context) }
    override fun onDisabled(context: Context) { PlannerWidgetScheduler.reconcile(context) }
    override fun onDeleted(context: Context, ids: IntArray) { PlannerWidgetScheduler.reconcile(context) }
    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        PlannerWidgetScheduler.refresh(context)
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        if (intent.action == ACTION_REFRESH) PlannerWidgetScheduler.refresh(context)
    }

    companion object { const val ACTION_REFRESH = "org.personal.campusplanner.WIDGET_REFRESH" }
}

class PlannerCoursesWidgetProvider : PlannerWidgetProvider()
class PlannerTasksWidgetProvider : PlannerWidgetProvider()

class PlannerWidgetEventsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        PlannerWidgetScheduler.reconcile(context)
    }
}
