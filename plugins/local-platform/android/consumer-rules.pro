# 随本地平台库分发的混淆规则，保留 Tauri 反射参数、JNI 入口和 Android 系统组件。
# 防止发布优化重命名或移除由原生桥接、通知与小组件调度间接调用的类。
-keep class org.personal.campusplanner.LocalPlatformPlugin { *; }
-keep class org.personal.campusplanner.WorkspaceIdentityArgs { *; }
-keep class org.personal.campusplanner.NativeStorage { *; }
-keep class org.personal.campusplanner.XxtNativeBridge { *; }
-keep class org.personal.campusplanner.XxtReminderScheduler { *; }
-keep class org.personal.campusplanner.XxtBackgroundScheduler { *; }
-keep class org.personal.campusplanner.XxtArgs { *; }
-keep class org.personal.campusplanner.AppUpdateArgs { *; }
-keepclasseswithmembernames class * { native <methods>; }
-keep class org.personal.campusplanner.PlannerWidgetBridge { *; }
-keep class org.personal.campusplanner.PlannerWidgetScheduler { *; }
-keep class org.personal.campusplanner.PlannerCoursesWidgetProvider { *; }
-keep class org.personal.campusplanner.PlannerTasksWidgetProvider { *; }
-keep class org.personal.campusplanner.PlannerWidgetEventsReceiver { *; }
-keep class org.personal.campusplanner.PlannerWidgetWorker { *; }
-keep class org.personal.campusplanner.PlannerWidgetTickWorker { *; }
