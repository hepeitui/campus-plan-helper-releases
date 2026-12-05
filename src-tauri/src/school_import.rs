//! Windows school-import webview seam.
//!
//! The child webview is deliberately not given an invoke handler or application
//! state. `capture_school` accepts only bounded visible-table text or
//! whitelisted course records collected by the platform webview adapter; never
//! cookies, headers, or credentials.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::{LazyLock, Mutex}};

#[cfg(feature = "desktop")]
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const SCHOOL_IMPORT_LABEL: &str = "school-import-ncst";
const SCHOOL_CONTROLS_LABEL: &str = "school-import-controls";
const SCHOOL_URL: &str = "https://xjw1.ncst.edu.cn/student/courseSelect/courseSelectResult/index";
const MAX_CAPTURE_BYTES: usize = 512 * 1024;
static ACTIVE_SCHOOL_URL: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(SCHOOL_URL.to_owned()));
static ACTIVE_SCHOOL_PROTOCOL: LazyLock<Mutex<Option<SchoolProtocol>>> = LazyLock::new(|| Mutex::new(None));
static ACTIVE_ADAPTER: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchoolProtocol { Urp, Zhengfang, Qiangzhi, Kingosoft }
#[cfg(feature = "desktop")]
static SCHOOL_LOADS: LazyLock<tokio::sync::watch::Sender<u64>> =
    LazyLock::new(|| tokio::sync::watch::channel(0).0);
fn active_school_url() -> &'static Mutex<String> { &ACTIVE_SCHOOL_URL }
fn school_entry_url(key: &str, raw: Option<String>) -> Result<String, String> {
    let value = raw.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
        .unwrap_or_else(|| if key == "ncst" { SCHOOL_URL.to_owned() } else { String::new() });
    let parsed = url::Url::parse(&value).map_err(|_| "SCHOOL_URL_INVALID".to_owned())?;
    if parsed.scheme() != "https" || parsed.username() != "" || parsed.password().is_some() || parsed.host_str().is_none() {
        return Err("SCHOOL_URL_MUST_BE_HTTPS".to_owned());
    }
    Ok(value)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchoolCapture {
    pub status: String,
    pub origin: String,
    pub tables: Vec<Vec<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<SchoolProtocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_schedule: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchoolTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[cfg(feature = "desktop")]
fn show_school_controls(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(SCHOOL_CONTROLS_LABEL) {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let builder = WebviewWindowBuilder::new(
        app,
        SCHOOL_CONTROLS_LABEL,
        WebviewUrl::App("index.html?school-import-controls=1".into()),
    )
    .title("课表导入操作")
    .inner_size(360.0, 220.0)
    .resizable(false);
    #[cfg(not(target_os = "android"))]
    let builder = builder.always_on_top(true);
    builder
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(all(feature = "desktop", windows))]
async fn disable_school_http_cache(window: &tauri::WebviewWindow) -> Result<(), String> {
    // Cache control requires the Network domain to be enabled in this target's
    // DevTools session. Await both callbacks before any school navigation.
    for enable_network in [true, false] {
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (completed_tx, completed_rx) = tokio::sync::oneshot::channel();
        window.with_webview(move |webview| {
            let callback = webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(
                Box::new(move |status, _| {
                    let _ = completed_tx.send(status.is_ok());
                    Ok(())
                }),
            );
            let (method, parameters) = if enable_network {
                (windows_core::w!("Network.enable"), windows_core::w!("{}"))
            } else {
                (windows_core::w!("Network.setCacheDisabled"), windows_core::w!("{\"cacheDisabled\":true}"))
            };
            // This affects only this target's HTTP cache, not cookies or storage.
            let result = unsafe {
                webview.controller().CoreWebView2().and_then(|core| {
                    core.CallDevToolsProtocolMethod(method, parameters, &callback)
                })
            };
            let _ = started_tx.send(result.is_ok());
        }).map_err(|_| "SCHOOL_CACHE_SETUP_FAILED".to_owned())?;
        let completed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            if !started_rx.await.unwrap_or(false) {
                return false;
            }
            completed_rx.await.unwrap_or(false)
        }).await.unwrap_or(false);
        if !completed {
            return Err("SCHOOL_CACHE_SETUP_FAILED".into());
        }
    }
    Ok(())
}

/// Opens the only supported school site in an isolated child webview.
///
/// The child is intentionally not registered with the application's invoke
/// handler, so page JavaScript cannot call privileged application commands.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn open_school_import(app: AppHandle, school_key: String, entry_url: Option<String>, protocol: Option<SchoolProtocol>, adapter_id: Option<String>) -> Result<(), String> {
    if let Some(id) = &adapter_id {
        if super::school_adapter_resources::script(id).is_none() { return Err("SCHOOL_ADAPTER_NOT_FOUND".into()); }
    }
    super::school_adapter::cancel();
    *ACTIVE_ADAPTER.lock().map_err(|_| "SCHOOL_STATE_LOCKED")? = adapter_id;
    let school_url = school_entry_url(&school_key, entry_url)?;
    *active_school_url().lock().map_err(|_| "SCHOOL_STATE_LOCKED".to_owned())? = school_url.clone();
    *ACTIVE_SCHOOL_PROTOCOL.lock().map_err(|_| "SCHOOL_STATE_LOCKED".to_owned())? = protocol;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let app_for_task = app.clone();
    app.run_on_main_thread(move || {
        let result: Result<tauri::WebviewWindow, String> = (|| {
            if let Some(window) = app_for_task.get_webview_window(SCHOOL_IMPORT_LABEL) {
                return Ok(window);
            }
            let window = WebviewWindowBuilder::new(
                &app_for_task,
                SCHOOL_IMPORT_LABEL,
                WebviewUrl::External(url::Url::parse("about:blank").map_err(|_| "SCHOOL_URL_INVALID")?),
            )
            .title("教务系统课表导入")
            .on_page_load(|_, payload| {
                if payload.event() == tauri::webview::PageLoadEvent::Started { super::school_adapter::cancel(); }
                if payload.event() == tauri::webview::PageLoadEvent::Finished {
                    SCHOOL_LOADS.send_modify(|generation| *generation += 1);
                }
            })
            .inner_size(1100.0, 760.0)
            .resizable(true)
            .build()
            .map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?;
            window.on_window_event(|event| {
                if matches!(event, tauri::WindowEvent::Destroyed) { super::school_adapter::cancel(); }
            });
            Ok(window)
        })();
        let _ = sender.send(result);
    }).map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?;
    let window = receiver.await.map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())??;
    #[cfg(windows)]
    disable_school_http_cache(&window).await?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let app_for_task = app.clone();
    app.run_on_main_thread(move || {
        let result: Result<(), String> = (|| {
            let url = school_url.parse().map_err(|_| "SCHOOL_URL_INVALID".to_owned())?;
            window.navigate(url).map_err(|_| "SCHOOL_NAVIGATION_FAILED".to_owned())?;
            window.show().map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?;
            window.set_focus().map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?;
            show_school_controls(&app_for_task).map_err(|_| "SCHOOL_CONTROLS_FAILED".to_owned())?;
            Ok(())
        })();
        let _ = sender.send(result);
    }).map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?;
    receiver.await.map_err(|_| "SCHOOL_WINDOW_FAILED".to_owned())?
}

/// Navigates only a known timetable route and waits for loaded table readiness.
#[cfg_attr(feature = "desktop", tauri::command)]
#[cfg(feature = "desktop")]
pub async fn navigate_school_import(app: AppHandle) -> Result<(), String> {
    let entry = active_school_url().lock().map_err(|_| "SCHOOL_STATE_LOCKED".to_owned())?.clone();
    let entry = url::Url::parse(&entry).map_err(|_| "SCHOOL_URL_INVALID".to_owned())?;
    if entry.host_str() != Some("xjw1.ncst.edu.cn") {
        return Err("SCHOOL_NAVIGATION_UNAVAILABLE".into());
    }
    let mut loads = SCHOOL_LOADS.subscribe();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let app_for_task = app.clone();
    app.run_on_main_thread(move || {
        let result = (|| {
            let window = app_for_task.get_webview_window(SCHOOL_IMPORT_LABEL).ok_or("SCHOOL_WINDOW_NOT_OPEN")?;
            window.navigate(SCHOOL_URL.parse().map_err(|e| format!("invalid school URL: {e}"))?).map_err(|e| e.to_string())
        })();
        let _ = sender.send(result);
    }).map_err(|e| e.to_string())?;
    receiver.await.map_err(|_| "SCHOOL_NAVIGATION_FAILED".to_owned())??;
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loads.changed().await.map_err(|_| "SCHOOL_NAVIGATION_FAILED".to_owned())?;
        // Poll actual DOM readiness, not an assumed page-load duration.
        let mut checks = tokio::time::interval(std::time::Duration::from_millis(100));
        loop {
            checks.tick().await;
            match capture_school(app.clone()).await {
                Ok(_) => return Ok(()),
                Err(error) if error == "SCHOOL_TABLE_NOT_FOUND" || error == "SCHOOL_PAGE_LOADING" => {},
                Err(error) => return Err(error),
            }
        }
    }).await.map_err(|_| "SCHOOL_NAVIGATION_TIMEOUT".to_owned())?
}

/// Closes the child webview. WebView2's private profile is owned by the
/// application process; destroying the child prevents retaining a live page.
/// Cookie/cache deletion is delegated to the platform webview profile when
/// available; Tauri 2.12 does not expose a synchronous cross-platform API for
/// clearing it, so this command never attempts to inspect or export cookies.
#[cfg_attr(feature = "desktop", tauri::command)]
#[cfg(feature = "desktop")]
pub fn close_school_import(app: AppHandle) -> Result<(), String> {
    super::school_adapter::cancel();
    if let Some(window) = app.get_webview_window(SCHOOL_IMPORT_LABEL) {
        window.close().map_err(|e| e.to_string())?;
    }
    if let Some(window) = app.get_webview_window(SCHOOL_CONTROLS_LABEL) {
        window.close().map_err(|e| e.to_string())?;
    }
    if let Some(window) = app.get_webview_window("main") {
        window.show().map_err(|e| e.to_string())?;
        #[cfg(not(target_os = "android"))]
        window.unminimize().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Extracts bounded visible table text from the already authenticated child webview.
/// The browser session remains native-only; this returns table cells, never cookies.
#[cfg_attr(feature = "desktop", tauri::command)]
#[cfg(feature = "desktop")]
pub async fn capture_school(app: AppHandle) -> Result<SchoolCapture, String> {
    let window = app.get_webview_window(SCHOOL_IMPORT_LABEL).ok_or("SCHOOL_WINDOW_NOT_OPEN")?;
    let adapter_id = ACTIVE_ADAPTER.lock().map_err(|_| "SCHOOL_STATE_LOCKED")?.clone();
    if let Some(adapter_id) = adapter_id {
        let imported_schedule = super::school_adapter::capture(&app, &adapter_id).await?;
        let origin = window.url().map_err(|e| e.to_string())?.origin().ascii_serialization();
        return Ok(SchoolCapture { status: "manual_mapping_required".into(), origin, tables: vec![], protocol: None, protocol_data: None, adapter_id: Some(adapter_id), imported_schedule: Some(imported_schedule) });
    }
    // Execute inside the authenticated WebView; no session credential crosses IPC.
    let script = include_str!("school_table_capture.js");
    let (sender, receiver) = tokio::sync::oneshot::channel::<String>();
    let sender = std::sync::Arc::new(std::sync::Mutex::new(Some(sender)));
    let callback_sender = std::sync::Arc::clone(&sender);
    window.eval_with_callback(script, move |value| {
        if let Ok(mut slot) = callback_sender.lock() {
            if let Some(sender) = slot.take() {
                let _ = sender.send(value);
            }
        }
    }).map_err(|e| e.to_string())?;
    let value = tokio::time::timeout(std::time::Duration::from_secs(8), receiver)
        .await
        .map_err(|_| "SCHOOL_CAPTURE_TIMEOUT".to_owned())?
        .map_err(|_| "SCHOOL_CAPTURE_CANCELLED".to_owned())?;
    if value.len() > MAX_CAPTURE_BYTES {
        return Err("SCHOOL_CAPTURE_TOO_LARGE".into());
    }
    let result: serde_json::Value = serde_json::from_str(&value)
        .map_err(|_| "SCHOOL_CAPTURE_INVALID".to_owned())?;
    if let Some(error) = result.get("error").and_then(serde_json::Value::as_str) {
        return Err(error.to_owned());
    }
    let tables = result.get("tables").cloned().unwrap_or_else(|| serde_json::json!([]));
    let tables: Vec<Vec<Vec<String>>> = serde_json::from_value(tables)
        .map_err(|_| "SCHOOL_CAPTURE_INVALID".to_owned())?;
    let protocol = result.get("protocol").cloned()
        .map(serde_json::from_value::<SchoolProtocol>).transpose()
        .map_err(|_| "SCHOOL_CAPTURE_INVALID".to_owned())?;
    let protocol_data = result.get("protocolData").filter(|_| protocol.is_some()).cloned();
    if tables.is_empty() && protocol_data.is_none() {
        return Err("SCHOOL_TABLE_NOT_FOUND".into());
    }
    let origin = window.url().map_err(|e| e.to_string())?.origin().ascii_serialization();
    let selected = *ACTIVE_SCHOOL_PROTOCOL.lock().map_err(|_| "SCHOOL_STATE_LOCKED".to_owned())?;
    Ok(SchoolCapture { status: "manual_mapping_required".into(), origin, tables, protocol: selected.or(protocol), protocol_data, adapter_id: None, imported_schedule: None })
}

pub fn parse_visible_table(payload: &str) -> Result<SchoolTable, String> {
    if payload.len() > MAX_CAPTURE_BYTES {
        return Err("SCHOOL_CAPTURE_TOO_LARGE".into());
    }
    let lower = payload.to_ascii_lowercase();
    for marker in ["password", "passwd", "验证码", "captcha", "登录", "login"] {
        if lower.contains(marker) {
            return Err("SCHOOL_LOGIN_PAGE".into());
        }
    }
    let text = strip_tags(payload);
    let lines: Vec<Vec<String>> = text
        .lines()
        .map(|line| line.split_whitespace().map(str::to_owned).collect())
        .filter(|cells: &Vec<String>| !cells.is_empty())
        .take(501)
        .collect();
    if lines.len() < 2 || lines[0].len() < 2 {
        return Err("SCHOOL_TABLE_NOT_FOUND".into());
    }
    let width = lines[0].len();
    let rows: Vec<Vec<String>> = lines[1..]
        .iter()
        .filter(|row| row.len() == width)
        .take(500)
        .cloned()
        .collect();
    if rows.is_empty() {
        return Err("SCHOOL_TABLE_NOT_FOUND".into());
    }
    Ok(SchoolTable { headers: lines[0].clone(), rows })
}

fn strip_tags(input: &str) -> String {
    let mut output = String::with_capacity(input.len().min(MAX_CAPTURE_BYTES));
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => output.push(ch),
            _ => {}
        }
    }
    output
}

#[allow(dead_code)]
fn _stable_columns(table: &SchoolTable) -> BTreeMap<String, usize> {
    table.headers.iter().cloned().enumerate().map(|(i, h)| (h, i)).collect()
}
