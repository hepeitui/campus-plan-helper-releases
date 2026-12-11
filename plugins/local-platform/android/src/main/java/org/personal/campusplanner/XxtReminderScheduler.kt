// 适配 Android 通知频道、权限状态和按工作区区分的提醒闹钟。
// 精确闹钟需系统授权，否则使用非精确调度；通知实际提交前再次检查权限并返回结果。
package org.personal.campusplanner

import android.Manifest
import android.app.*
import android.content.*
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings

object XxtReminderScheduler {
    const val ACTION = "org.personal.campusplanner.XXT_REMINDER"
    // 在支持通知频道的系统上建立学习通提醒和后台状态频道。
    @JvmStatic fun channels(context: Context) {
        if (Build.VERSION.SDK_INT >= 26) {
            val manager = context.getSystemService(NotificationManager::class.java)
            manager.createNotificationChannel(NotificationChannel("xxt_deadlines", "学习通截止与开考提醒", NotificationManager.IMPORTANCE_HIGH).apply { lockscreenVisibility = Notification.VISIBILITY_PRIVATE })
            manager.createNotificationChannel(NotificationChannel("xxt_sync_status", "学习通后台状态", NotificationManager.IMPORTANCE_LOW).apply { lockscreenVisibility = Notification.VISIBILITY_PRIVATE })
        }
    }
    // 汇总通知、精确闹钟和后台运行限制的当前状态，供原生调度判断。
    @JvmStatic fun permissions(context: Context): String {
        channels(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        val granted = (Build.VERSION.SDK_INT < 33 || context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) && (Build.VERSION.SDK_INT < 24 || manager.areNotificationsEnabled()) && (Build.VERSION.SDK_INT < 26 || manager.getNotificationChannel("xxt_deadlines").importance != NotificationManager.IMPORTANCE_NONE)
        val exact = Build.VERSION.SDK_INT < 31 || context.getSystemService(AlarmManager::class.java).canScheduleExactAlarms()
        val restricted = Build.VERSION.SDK_INT >= 28 && context.getSystemService(ActivityManager::class.java).isBackgroundRestricted
        return org.json.JSONArray(listOf(if (granted) "granted" else "denied", if (exact) "granted" else "denied", if (restricted) "restricted" else "scheduled")).toString()
    }
    // 替换指定工作区的闹钟；非正时间表示撤销，无精确权限则使用非精确闹钟。
    @JvmStatic fun schedule(context: Context, workspaceId: String, at: Long, exact: Boolean) {
        val alarm = context.getSystemService(AlarmManager::class.java)
        val intent = Intent(context, XxtReminderReceiver::class.java).setAction(ACTION).setData(Uri.Builder().scheme("campus-planner").authority("xxt-reminder").appendPath(workspaceId).build())
        val pending = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        alarm.cancel(pending)
        if (at <= 0) { pending.cancel(); return }
        if (exact && (Build.VERSION.SDK_INT < 31 || alarm.canScheduleExactAlarms())) {
            try { alarm.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pending); return } catch (_: SecurityException) { }
        }
        alarm.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pending)
    }
    // 发出锁屏上隐去内容的截止或开考提醒，并报告通知是否提交给系统。
    @JvmStatic fun notify(context: Context, jobId: String, title: String, body: String): Boolean {
        channels(context)
        if (org.json.JSONArray(permissions(context)).getString(0) != "granted") return false
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(context, "xxt_deadlines") else Notification.Builder(context)
        val notification = builder.setSmallIcon(android.R.drawable.ic_dialog_info).setContentTitle(title).setContentText(body).setStyle(Notification.BigTextStyle().bigText(body)).setVisibility(Notification.VISIBILITY_PRIVATE).setOnlyAlertOnce(true).setAutoCancel(true).build()
        try { context.getSystemService(NotificationManager::class.java).notify(jobId, 0, notification); return true }
        catch (_: SecurityException) { return false }
    }
}
