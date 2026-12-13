// 向 Android 小组件提供原生工作区的只读快照入口。
// 加载 Rust 动态库并通过 JNI 返回投影，不向 WebView 挂载接口。
package org.personal.campusplanner

import android.content.Context

/** 只读投影，仅供原生代码读取，不挂载到任何 WebView。 */
object PlannerWidgetBridge {
    init { System.loadLibrary("personal_campus_daily_helper") }
    // 通过 JNI 读取当前工作区的课程与任务快照，以 JSON 返回。
    external fun nativeSnapshot(context: Context): String
}
