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
