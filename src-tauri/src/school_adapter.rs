// 本地教务适配器宿主：向隔离网页注入固定脚本，接收有界候选并协调本人交互。
// 以内存待处理请求和运行代次取消旧操作，白名单净化结果后才交给导入预览。
//! 独立实现的适配器宿主，仅在内存中加载本地固定版本的适配器。
use std::sync::{atomic::{AtomicBool, AtomicU64, Ordering}, LazyLock, Mutex};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
static GENERATION: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
static PENDING: LazyLock<Mutex<Option<(u64, String)>>> = LazyLock::new(|| Mutex::new(None));
// 仅拷贝指定字段及有界的简单值，并单独限制周次数组。
fn whitelist(value: &Value, keys: &[&str]) -> Result<Value, String> {
    let object = value.as_object().ok_or("SCHOOL_ADAPTER_INVALID_DATA")?;
    let mut result = serde_json::Map::new();
    for key in keys {
        if let Some(value) = object.get(*key) {
            if value.is_null() || value.is_boolean() || value.is_number() || value.as_str().is_some_and(|s| s.len() <= 8192)
                || (*key == "weeks" && value.as_array().is_some_and(|a| a.len() <= 100 && a.iter().all(|v| v.as_u64().is_some_and(|n| n > 0 && n <= 100)))) {
                result.insert((*key).to_owned(), value.clone());
            }
        }
    }
    Ok(Value::Object(result))
}
// 检查记录数组的行数上限，并逐行筛除非白名单字段。
fn records(value: &Value, keys: &[&str], max: usize) -> Result<Value, String> {
    let rows = value.as_array().filter(|rows| rows.len() <= max).ok_or("SCHOOL_ADAPTER_INVALID_DATA")?;
    rows.iter().map(|row| whitelist(row, keys)).collect::<Result<Vec<_>, _>>().map(Value::Array)
}
// 净化适配器交回的课程、节次和学期配置，只保留可用于课表预览的数据。
fn sanitize(value: &Value) -> Result<Value, String> {
    let course_keys = ["name","teacher","position","day","startSection","endSection","weeks","color","customStartTime","customEndTime","isCustomTime","remark","credit"];
    let config_keys = ["semesterStartDate","semesterTotalWeeks","firstDayOfWeek","showWeekend","maxSection"];
    let mut result = serde_json::json!({
        "courses": records(&value["courses"], &course_keys, 5000)?,
        "timeSlots": records(&value["timeSlots"], &["number","startTime","endTime"], 100)?,
        "config": whitelist(&value["config"], &config_keys)?
    });
    if let Some(combo) = value.get("comboSchedule") {
        let mut safe = whitelist(combo, &["name","semesterStartDate","semesterTotalWeeks"])?;
        if let Some(courses) = combo.get("courses") { safe["courses"] = records(courses, &course_keys, 5000)?; }
        if let Some(slots) = combo.get("timeSlots") { safe["timeSlots"] = records(slots, &["number","startTime","endTime"], 100)?; }
        if let Some(config) = combo.get("config") { safe["config"] = whitelist(config, &config_keys)?; }
        result["comboSchedule"] = safe;
    }
    Ok(result)
}
// 递增运行代次并清除待答交互，使旧的采集和回复失效。
pub fn cancel() { GENERATION.fetch_add(1, Ordering::SeqCst); if let Ok(mut p) = PENDING.lock() { *p = None; } }
// 从隔离窗口读取宿主脚本的结果，设定等待时限和 JSON 大小上限。
async fn evaluate(window: &tauri::WebviewWindow, script: &str) -> Result<Value, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = std::sync::Arc::new(Mutex::new(Some(tx)));
    // 只将脚本完成后的首个结果交给等待它的单次通道。
    window.eval_with_callback(script, move |value| { if let Ok(mut tx) = tx.lock() { if let Some(tx) = tx.take() { let _ = tx.send(value); } } }).map_err(|e| e.to_string())?;
    let raw = tokio::time::timeout(std::time::Duration::from_secs(5), rx).await.map_err(|_| "SCHOOL_CAPTURE_TIMEOUT")?.map_err(|_| "SCHOOL_CAPTURE_CANCELLED")?;
    if raw.len() > 512 * 1024 { return Err("SCHOOL_CAPTURE_TOO_LARGE".into()); }
    serde_json::from_str(&raw).map_err(|_| "SCHOOL_ADAPTER_INVALID_DATA".into())
}
// 仅接收操作浮窗对当前交互的有效回复，并转给对应的适配脚本。
#[tauri::command]
pub async fn resolve_school_adapter_interaction(window: tauri::WebviewWindow, request_id: String, value: Value) -> Result<(), String> {
    if window.label() != "school-import-controls" { return Err("SCHOOL_INTERACTION_UNTRUSTED".into()); }
    if !(value.is_null() || value.is_boolean() || value.is_number() || value.as_str().is_some_and(|s| s.len() <= 8192)) { return Err("SCHOOL_INTERACTION_INVALID".into()); }
    let generation = GENERATION.load(Ordering::SeqCst);
    {
        let mut pending = PENDING.lock().map_err(|_| "SCHOOL_STATE_LOCKED")?;
        if pending.as_ref() != Some(&(generation, request_id.clone())) { return Err("SCHOOL_INTERACTION_STALE".into()); }
        *pending = None;
    }
    let remote = window.app_handle().get_webview_window(super::school_import::SCHOOL_IMPORT_LABEL).ok_or("SCHOOL_WINDOW_NOT_OPEN")?;
    let script = format!("window.__campusSchoolAdapter && window.__campusSchoolAdapter.resolve({}, {})", serde_json::to_string(&request_id).unwrap(), value);
    evaluate(&remote, &script).await?;
    Ok(())
}
// 独占运行本地教务适配器，轮询交互与候选；离开原页面来源时取消。
pub async fn capture(app: &AppHandle, adapter_id: &str) -> Result<Value, String> {
    let source = super::school_adapter_resources::script(adapter_id).ok_or("SCHOOL_ADAPTER_NOT_FOUND")?;
    if RUNNING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("SCHOOL_CAPTURE_BUSY".into()); }
    struct Release;
    // 采集退出时释放运行标记并清除未完成的交互。
    impl Drop for Release { fn drop(&mut self) { RUNNING.store(false, Ordering::SeqCst); if let Ok(mut p) = PENDING.lock() { *p = None; } } }
    let _release = Release;
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let window = app.get_webview_window(super::school_import::SCHOOL_IMPORT_LABEL).ok_or("SCHOOL_WINDOW_NOT_OPEN")?;
    let origin = window.url().map_err(|e| e.to_string())?.origin();
    let script = format!("({})({}, {}); true", include_str!("school_adapter_host.js"), serde_json::to_string(source).unwrap(), serde_json::to_string(&generation.to_string()).unwrap());
    evaluate(&window, &script).await?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(180), async {
        loop {
            if GENERATION.load(Ordering::SeqCst) != generation || window.url().map_err(|e| e.to_string())?.origin() != origin { return Err("SCHOOL_CAPTURE_CANCELLED".to_owned()); }
            let state = evaluate(&window, "window.__campusSchoolAdapter ? window.__campusSchoolAdapter.poll() : null").await?;
            if state.get("runId").and_then(Value::as_str) != Some(generation.to_string().as_str()) { return Err("SCHOOL_CAPTURE_CANCELLED".into()); }
            if let Some(error) = state.get("error").and_then(Value::as_str) { return Err(error.to_owned()); }
            if let Some(interaction) = state.get("interaction") {
                let id = interaction.get("requestId").and_then(Value::as_str).ok_or("SCHOOL_INTERACTION_INVALID")?;
                *PENDING.lock().map_err(|_| "SCHOOL_STATE_LOCKED")? = Some((generation, id.to_owned()));
                app.emit_to("school-import-controls", "school-adapter-interaction", interaction).map_err(|e| e.to_string())?;
            }
            if state.get("done").and_then(Value::as_bool) == Some(true) { return sanitize(state.get("payload").ok_or("SCHOOL_ADAPTER_INVALID_DATA")?); }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }).await.map_err(|_| "SCHOOL_CAPTURE_TIMEOUT".to_owned()).and_then(|value| value);
    let _ = window.eval("window.__campusSchoolAdapter && window.__campusSchoolAdapter.cancel()");
    result
}
