package org.personal.campusplanner

import android.content.Context

/** Native-only, read-only projection. Never attached to a WebView. */
object PlannerWidgetBridge {
    init { System.loadLibrary("campus_planner_lib") }
    external fun nativeSnapshot(context: Context): String
}
