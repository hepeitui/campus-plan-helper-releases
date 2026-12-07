// Android 仪器测试覆盖无 Activity 的 JNI 后台入口、联网门禁、取消及通知权限拒绝。
// 工作区相关用例共用进程内隔离沙箱，确认缺少已保存授权时失败且不创建用户工作区。
package org.personal.campusplanner

import android.content.Context
import android.content.ContextWrapper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.*
import androidx.work.testing.WorkManagerTestInitHelper
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first

@RunWith(AndroidJUnit4::class)
class XxtBackgroundTest {
    companion object {
        // JNI intentionally pins one application context per process. Every test uses
        // the same isolated sandbox, never the installed user's workspace.
        private val sandbox: Context by lazy {
            val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext
            val directory = File(app.cacheDir, "xxt-headless-${UUID.randomUUID()}").apply { mkdirs() }
            object : ContextWrapper(app) {
                override fun getApplicationContext(): Context = this
                override fun getNoBackupFilesDir(): File = directory
            }
        }
    }
    private fun isolatedContext(): Context = sandbox
    private fun assertNoWorkspaceCreated(context: Context) {
        assertFalse(context.noBackupFilesDir.walkTopDown().any { it.isFile && (it.name == "planner.sqlite3" || it.name == "workspace-id" || it.parentFile?.name == "identities") })
    }
    @Test fun coldJniDoesNotCreateWorkspaceOrLaunchActivity() {
        val context = isolatedContext()
        val result = JSONObject(XxtNativeBridge.nativeRunBatch(context, UUID.randomUUID().toString(), UUID.randomUUID().toString(), UUID.randomUUID().toString()))
        assertTrue("Missing saved workspace must fail closed", result.has("error"))
        assertNoWorkspaceCreated(context)
        XxtNativeBridge.nativeCancel(UUID.randomUUID().toString(), UUID.randomUUID().toString())
    }
    @Test fun workManagerNetworkGateAndCancellationDoNotRequireActivity() {
        val context = isolatedContext()
        WorkManagerTestInitHelper.initializeTestWorkManager(context, Configuration.Builder().setExecutor(androidx.work.testing.SynchronousExecutor()).setMinimumLoggingLevel(android.util.Log.ERROR).build())
        val manager=WorkManager.getInstance(context)
        val request=OneTimeWorkRequestBuilder<XxtSyncWorker>().setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).setInputData(workDataOf("workspaceId" to UUID.randomUUID().toString(), "grantId" to UUID.randomUUID().toString())).build()
        manager.enqueue(request).result.get(10,TimeUnit.SECONDS)
        assertEquals(WorkInfo.State.ENQUEUED,manager.getWorkInfoById(request.id).get(10,TimeUnit.SECONDS)!!.state)
        assertNoWorkspaceCreated(context)
        manager.cancelWorkById(request.id).result.get(10,TimeUnit.SECONDS)
        val state=manager.getWorkInfoById(request.id).get(10,TimeUnit.SECONDS)!!.state
        assertEquals(WorkInfo.State.CANCELLED,state)
        assertNoWorkspaceCreated(context)
    }
    @Test fun networkReleaseWithoutSavedAuthorizationFailsClosed() {
        val context = isolatedContext()
        WorkManagerTestInitHelper.initializeTestWorkManager(context, Configuration.Builder().setExecutor(androidx.work.testing.SynchronousExecutor()).build())
        val manager=WorkManager.getInstance(context)
        val request=OneTimeWorkRequestBuilder<XxtSyncWorker>().setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).setInputData(workDataOf("workspaceId" to UUID.randomUUID().toString(), "grantId" to UUID.randomUUID().toString())).build()
        manager.enqueue(request).result.get(10,TimeUnit.SECONDS)
        WorkManagerTestInitHelper.getTestDriver(context)!!.setAllConstraintsMet(request.id)
        val result=kotlinx.coroutines.runBlocking { kotlinx.coroutines.withTimeout(10000) { manager.getWorkInfoByIdFlow(request.id).first { it?.state?.isFinished == true } } }
        assertEquals(WorkInfo.State.FAILED,result!!.state)
        assertNoWorkspaceCreated(context)
    }
    @Test fun deniedNotificationPermissionCannotSubmit() {
        val context=InstrumentationRegistry.getInstrumentation().targetContext.applicationContext
        org.junit.Assume.assumeTrue("Run this case with POST_NOTIFICATIONS denied", android.os.Build.VERSION.SDK_INT >= 33 && context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED)
        val permissions=org.json.JSONArray(XxtReminderScheduler.permissions(context))
        assertEquals("denied",permissions.getString(0))
        assertFalse(XxtReminderScheduler.notify(context,"instrumentation-denied","测试","不得提交"))
    }
}
