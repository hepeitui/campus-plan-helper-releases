// 管理独立教务 WebView 会话、本人选择的适配脚本和候选课表读取交互。
// 以来源、会话代次和期限约束执行结果，仅返回待预览候选，不导出 Cookie 或开放远程特权桥接。
package org.personal.campusplanner

import android.app.Activity
import android.app.AlertDialog
import android.app.Dialog
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.WindowManager
import android.webkit.*
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

/** 不提供 JavascriptInterface、Tauri invoke、Cookie 导出或远程特权 IPC。 */
// 使用宿主 Activity 管理独立教务窗口及其会话。
class SchoolImportPlugin(private val activity: Activity) {
    companion object { private const val LIMIT = 1_000_000 }
    private val handler = Handler(Looper.getMainLooper())
    private var session: Session? = null

    // 为一组学校参数和入口创建独立窗口，并记录候选读取的生命周期。
    private inner class Session(val args: SchoolOpenArgs, val entry: String) {
        val dialog = Dialog(activity)
        val web = WebView(activity)
        val message = TextView(activity)
        var prompt: AlertDialog? = null
        var generation = 0
        var loading = true
        var pending: Invoke? = null
        var runId: String? = null
        var runOrigin: String? = null
        var deadline = 0L
        var extract: Button? = null
    }

    // 仅接受含有效主机字段且不带用户信息的 HTTPS 地址。
    private fun https(url: String?): Boolean = try {
        val uri = Uri.parse(url ?: "")
        uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.userInfo == null
    } catch (_: Exception) { false }

    // 取出 HTTPS 来源并省略默认端口，用于核对读取期间的页面来源。
    private fun origin(url: String): String {
        val uri = Uri.parse(url)
        return "https://${uri.host}" + if (uri.port == -1 || uri.port == 443) "" else ":${uri.port}"
    }

    // 清理当前读取状态，并将候选结果或取消原因回传给等待的命令。
    private fun finish(s: Session, error: String? = null, result: JSObject? = null) {
        val invoke = s.pending
        s.pending = null
        s.runId = null
        s.prompt?.dismiss()
        s.prompt = null
        s.web.evaluateJavascript("window.__campusSchoolAdapter?.cancel()", null)
        s.extract?.isEnabled = !s.loading
        if (result != null) {
            s.message.text = "候选已读取。请返回主界面核对预览并确认保存；尚未写入课程。"
            s.dialog.hide()
            invoke?.resolve(result)
        } else if (invoke != null) {
            s.message.text = error ?: "SCHOOL_CAPTURE_CANCELLED"
            invoke.reject(error ?: "SCHOOL_CAPTURE_CANCELLED")
        }
    }

    // 仅销毁当前会话的窗口和 WebView，不清除其他会话的 Cookie。
    private fun dispose(s: Session) {
        if (session !== s) return
        finish(s, "SCHOOL_CAPTURE_CANCELLED")
        session = null
        s.dialog.setOnDismissListener(null)
        s.dialog.dismiss()
        s.web.stopLoading()
        s.web.removeAllViews()
        s.web.destroy()
        // Android 的 Cookie 归原生会话所有，不能全局清除其他会话的 Cookie。
    }

    // 在界面线程关闭当前会话，关闭后完成主界面命令。
    fun close(invoke: Invoke) = activity.runOnUiThread {
        session?.let { dispose(it) }
        invoke.resolve()
    }

    // 取消正在进行的读取，将现有窗口重新打开到学校入口。
    fun navigate(invoke: Invoke) = activity.runOnUiThread {
        val s = session
        if (s == null) invoke.reject("SCHOOL_CAPTURE_CANCELLED")
        else {
            finish(s, "SCHOOL_CAPTURE_CANCELLED")
            s.dialog.show()
            s.web.loadUrl(s.entry)
            invoke.resolve()
        }
    }

    // 校验学校入口和适配参数后，打开隔离的教务 WebView 供用户本人登录。
    fun open(invoke: Invoke, args: SchoolOpenArgs) = activity.runOnUiThread {
        val entry = args.entryUrl
        if (!https(entry) || args.schoolKey.isBlank() ||
            (args.adapterId == null) != (args.adapterScript == null) ||
            args.hostScript.length > 300_000 || (args.adapterScript?.length ?: 0) > 500_000) {
            invoke.reject("SCHOOL_FORMAT_UNSUPPORTED")
            return@runOnUiThread
        }
        session?.let { dispose(it) }
        val s = Session(args, entry!!)
        session = s
        val layout = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        s.message.text = "请在 HTTPS 学校页面本人登录。认证跳转仍留在本原生窗口，不代表域名已经认证。仅在点击读取时运行本人选定的本地适配器；数据须返回主界面预览确认。"
        s.message.setPadding(16, 16, 16, 16)
        val extract = Button(activity).apply {
            text = "已登录，返回主界面读取候选"
            isEnabled = false
            // 登录完成按钮只隐藏教务窗口，读取须由用户回主界面发起。
            setOnClickListener {
                s.message.text = "请返回主界面点击“获取课表”开始预览读取；本窗口不会自动保存。"
                s.dialog.hide()
            }
        }
        s.extract = extract
        layout.addView(s.message)
        layout.addView(extract)
        // 关闭按钮直接释放当前会话，不启动读取。
        layout.addView(Button(activity).apply { text = "关闭"; setOnClickListener { dispose(s) } })
        layout.addView(s.web, LinearLayout.LayoutParams(-1, 0, 1f))
        s.dialog.setContentView(layout)
        // 系统取消或关闭窗口时释放当前会话。
        s.dialog.setOnCancelListener { dispose(s) }
        s.dialog.setOnDismissListener { if (session === s) dispose(s) }
        s.dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        s.web.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = false
            mediaPlaybackRequiresUserGesture = true
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(s.web, false)
        s.web.webChromeClient = object : WebChromeClient() {
            // 拒绝教务页面申请摄像头、麦克风等 WebView 权限。
            override fun onPermissionRequest(request: PermissionRequest) { request.deny() }
            // 拒绝教务页面的位置权限请求，且不保存选择。
            override fun onGeolocationPermissionsShowPrompt(url: String?, callback: GeolocationPermissions.Callback) {
                callback.invoke(url, false, false)
            }
            // 取消远程页面触发的文件选择，不向其提供本机文件。
            override fun onShowFileChooser(view: WebView?, callback: ValueCallback<Array<Uri>>?, params: FileChooserParams?): Boolean {
                callback?.onReceiveValue(null)
                return true
            }
        }
        s.web.webViewClient = object : WebViewClient() {
            // 阻止新版 WebView 的非 HTTPS 页面跳转。
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = !https(request.url.toString())
            // 对仅提供 URL 字符串的旧版 WebView 应用相同的 HTTPS 限制。
            @Deprecated("Older WebView")
            override fun shouldOverrideUrlLoading(view: WebView, url: String): Boolean = !https(url)
            // 为不符合 HTTPS 限制的资源请求返回拒绝响应。
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                if (https(request.url.toString())) return null
                return WebResourceResponse("text/plain", "UTF-8", 403, "HTTPS required", emptyMap(), java.io.ByteArrayInputStream(ByteArray(0)))
            }
            // 页面开始切换时使旧读取失效，并停下不受支持的加载。
            override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                s.generation++
                s.loading = true
                s.extract?.isEnabled = false
                finish(s, "SCHOOL_CAPTURE_CANCELLED")
                if (!https(url)) view.stopLoading()
            }
            // 仅在当前会话的最新 HTTPS 页面加载结束后启用返回操作。
            override fun onPageFinished(view: WebView, url: String?) {
                if (session !== s || view.url != url) return
                s.loading = false
                s.extract?.isEnabled = https(url)
            }
            // 遇到证书错误时中止连接和候选读取，并显示原因。
            override fun onReceivedSslError(view: WebView, ssl: SslErrorHandler, error: SslError) {
                ssl.cancel()
                finish(s, "SCHOOL_FORMAT_UNSUPPORTED")
                s.message.text = "学校证书无效，连接已拒绝。"
            }
        }
        s.dialog.show()
        s.dialog.window?.setLayout(-1, -1)
        s.web.loadUrl(s.entry)
        invoke.resolve()
    }

    // 核对会话、运行标识、页面代次与 HTTPS 来源，过滤过期的读取回调。
    private fun valid(s: Session, id: String, generation: Int): Boolean =
        session === s && s.runId == id && s.generation == generation &&
            !s.loading && https(s.web.url) && origin(s.web.url!!) == s.runOrigin

    // 限制结果大小，并将 WebView 返回的对象或 JSON 字符串解码为对象。
    private fun decode(encoded: String): JSONObject {
        require(encoded.length <= LIMIT * 6)
        val value = JSONArray("[$encoded]").get(0)
        return if (value is String) JSONObject(value) else value as JSONObject
    }

    // 为当前页面启动一次限时读取，有适配器时运行适配器，否则采集可见表格。
    fun capture(invoke: Invoke) = activity.runOnUiThread {
        val s = session
        if (s == null) { invoke.reject("SCHOOL_CAPTURE_CANCELLED"); return@runOnUiThread }
        if (s.pending != null) { invoke.reject("SCHOOL_CAPTURE_BUSY"); return@runOnUiThread }
        if (s.loading || !https(s.web.url)) { invoke.reject("SCHOOL_LOGIN_REQUIRED"); return@runOnUiThread }
        val id = UUID.randomUUID().toString()
        val generation = s.generation
        s.pending = invoke
        s.runId = id
        s.runOrigin = origin(s.web.url!!)
        s.deadline = SystemClock.elapsedRealtime() + 180_000
        s.dialog.show()
        s.extract?.isEnabled = false
        // 超时只取消仍与原会话、页面和运行标识匹配的读取。
        handler.postDelayed({
            if (valid(s, id, generation)) finish(s, "SCHOOL_CAPTURE_CANCELLED")
        }, 180_000)
        if (s.args.adapterScript == null) {
            // 通用采集只提取符合体积与行列上限的可见表格，交回主界面手动映射。
            s.web.evaluateJavascript("""
                (() => {
                  if(document.querySelector('input[type=password]')) return JSON.stringify({error:'SCHOOL_LOGIN_REQUIRED'});
                  const tables=[]; let size=0;
                  for(const table of document.querySelectorAll('table')) {
                    if(!table.getClientRects().length) continue;
                    const rows=[];
                    for(const row of table.rows) {
                      const cells=Array.from(row.cells,c=>c.innerText.trim());
                      size+=cells.reduce((n,t)=>n+t.length,0);
                      if(size>$LIMIT || rows.length>=2000 || cells.length>100) return JSON.stringify({error:'SCHOOL_FORMAT_UNSUPPORTED'});
                      if(cells.some(Boolean)) rows.push(cells);
                    }
                    if(rows.length) tables.push(rows);
                    if(tables.length>50) return JSON.stringify({error:'SCHOOL_FORMAT_UNSUPPORTED'});
                  }
                  return JSON.stringify(tables.length?{tables}:{error:'SCHOOL_FORMAT_UNSUPPORTED'});
                })()
            """.trimIndent()) { encoded ->
                if (!valid(s, id, generation)) return@evaluateJavascript
                try {
                    val data = decode(encoded)
                    if (data.has("error")) finish(s, if (data.optString("error") == "SCHOOL_LOGIN_REQUIRED") "SCHOOL_LOGIN_REQUIRED" else "SCHOOL_FORMAT_UNSUPPORTED")
                    else finish(s, result = JSObject().put("status", "manual_mapping_required")
                        .put("origin", s.runOrigin).put("tables", data.getJSONArray("tables")))
                } catch (_: Exception) { finish(s, "SCHOOL_FORMAT_UNSUPPORTED") }
            }
        } else {
            val script = "window.__campusSchoolAdapter = (${s.args.hostScript})(${JSONObject.quote(s.args.adapterScript)},${JSONObject.quote(id)});"
            // 适配器加载完成后，仅在原读取仍有效时开始轮询。
            s.web.evaluateJavascript(script) {
                if (valid(s, id, generation)) poll(s, id, generation)
            }
        }
    }

    // 在期限内轮询适配结果，校验完成数据或转交需要用户处理的交互。
    private fun poll(s: Session, id: String, generation: Int) {
        if (!valid(s, id, generation)) return
        if (SystemClock.elapsedRealtime() > s.deadline) { finish(s, "SCHOOL_CAPTURE_CANCELLED"); return }
        s.web.evaluateJavascript("JSON.stringify(window.__campusSchoolAdapter.poll())") { encoded ->
            if (!valid(s, id, generation)) return@evaluateJavascript
            try {
                val data = decode(encoded)
                require(data.getString("runId") == id)
                if (data.has("error") && data.optString("error").isNotEmpty()) {
                    finish(s, "SCHOOL_FORMAT_UNSUPPORTED")
                } else if (data.optBoolean("done")) {
                    val payload = data.getJSONObject("payload")
                    require(payload.toString().length <= LIMIT)
                    require(payload.opt("courses") is JSONArray || payload.opt("comboSchedule") is JSONObject || payload.opt("comboSchedule") is JSONArray)
                    finish(s, result = JSObject().put("status", "manual_mapping_required").put("origin", s.runOrigin)
                        .put("tables", JSONArray()).put("adapterId", s.args.adapterId).put("importedSchedule", payload))
                } else if (data.optJSONObject("interaction") != null) {
                    interact(s, id, generation, data.getJSONObject("interaction"))
                } else handler.postDelayed({ poll(s, id, generation) }, 150)
            } catch (_: Exception) { finish(s, "SCHOOL_FORMAT_UNSUPPORTED") }
        }
    }

    // 将适配器发出的输入、选择或提示请求呈现为原生对话框。
    private fun interact(s: Session, id: String, generation: Int, request: JSONObject) {
        val requestId = request.getString("requestId")
        val title = request.optString("title").take(200)
        val content = request.optString("content").take(5000)
        val builder = AlertDialog.Builder(activity).setTitle(title)
        // 仅将用户选择提交给仍有效的读取会话，然后继续轮询。
        fun resolve(value: Any?) {
            if (!valid(s, id, generation)) return
            s.prompt = null
            val json = JSONObject.wrap(value)?.toString() ?: "null"
            s.web.evaluateJavascript("window.__campusSchoolAdapter.resolve(${JSONObject.quote(requestId)},$json)") {
                if (valid(s, id, generation)) poll(s, id, generation)
            }
        }
        // 用户关闭提示或点击取消都结束本次读取。
        builder.setOnCancelListener { finish(s, "SCHOOL_CAPTURE_CANCELLED") }
        builder.setNegativeButton("取消") { _, _ -> finish(s, "SCHOOL_CAPTURE_CANCELLED") }
        when (request.getString("kind")) {
            "prompt" -> {
                val input = EditText(activity).apply {
                    setText(request.optString("defaultText").take(8192))
                    filters = arrayOf(android.text.InputFilter.LengthFilter(8192))
                }
                builder.setMessage(content).setView(input).setPositiveButton("确定") { _, _ -> resolve(input.text.toString()) }
            }
            "selection" -> {
                val items = request.getJSONArray("items")
                require(items.length() in 1..500)
                val labels = Array(items.length()) { index -> items.getString(index).take(500) }
                var selected = request.optInt("defaultSelectedIndex", 0).coerceIn(0, labels.lastIndex)
                builder.setSingleChoiceItems(labels, selected) { _, index -> selected = index }
                    .setPositiveButton("确定") { _, _ -> resolve(selected) }
            }
            "alert" -> builder.setMessage(content).setPositiveButton("继续") { _, _ -> resolve(true) }
            else -> { finish(s, "SCHOOL_FORMAT_UNSUPPORTED"); return }
        }
        s.prompt = builder.create()
        s.prompt?.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        s.prompt?.show()
    }
}
