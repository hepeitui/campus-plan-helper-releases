// 向 Android 小组件提供原生工作区的只读快照入口。
// 加载 Rust 动态库并通过 JNI 返回投影，不向 WebView 挂载接口。
package org.personal.campusplanner

import android.content.Context

/** Native-only, read-only projection. Never attached to a WebView. */
object PlannerWidgetBridge {
    init { System.loadLibrary("campus_planner_lib") }
    external fun nativeSnapshot(context: Context): String
}
