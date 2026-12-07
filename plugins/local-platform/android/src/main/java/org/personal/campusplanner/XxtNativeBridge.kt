// 学习通后台与提醒的原生 JNI 契约，连接初始化、批次读取、提醒核对和取消操作。
// 加载应用 Rust 库供工作线程与广播接收器调用，接口从不附着到 WebView。
package org.personal.campusplanner

import android.content.Context

/** Native-only bridge: never attached to a WebView. */
object XxtNativeBridge {
    init { System.loadLibrary("campus_planner_lib") }
    external fun nativeInitialize(context: Context): String
    external fun nativeRunBatch(context: Context, workspaceId: String, grantId: String, runId: String): String
    external fun nativeReconcile(context: Context): String
    external fun nativeFire(context: Context, workspaceId: String, jobId: String): String
    external fun nativeCancel(workspaceId: String, grantId: String)
}
