// 学习通后台与提醒的原生 JNI 契约，连接初始化、批次读取、提醒核对和取消操作。
// 加载应用 Rust 库供工作线程与广播接收器调用，接口从不附着到 WebView。
package org.personal.campusplanner

import android.content.Context

/** 桥接仅供原生代码调用，不挂载到任何 WebView。 */
object XxtNativeBridge {
    init { System.loadLibrary("personal_campus_daily_helper") }
    // 初始化原生 Android 后台环境，并请求刷新已启用的桌面小组件。
    external fun nativeInitialize(context: Context): String
    // 以工作区、授权和运行标识执行一个后台批次，返回 JSON 批次状态。
    external fun nativeRunBatch(context: Context, workspaceId: String, grantId: String, runId: String): String
    // 重新核对当前工作区的提醒，并按已保存的授权更新学习通后台调度。
    external fun nativeReconcile(context: Context): String
    // 触发指定提醒；提醒标识为空时处理该工作区全部到期提醒。
    external fun nativeFire(context: Context, workspaceId: String, jobId: String): String
    // 接受后台任务的工作区和授权标识，通知已初始化的原生同步停止。
    external fun nativeCancel(workspaceId: String, grantId: String)
}
