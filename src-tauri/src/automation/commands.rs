// 自动化 IPC 适配：查询或修改工作区授权，并转接通知、系统设置与登录启动操作。
// 复用父模块的调度与错误记录，平台权限申请与业务授权分别处理。
use super::{Automation, Result, XxtAutomationStatus};
use crate::{local_store::reminders::XxtAutomationPatch, xxt_sync::AutomationSettingsUpdate};
use std::sync::Arc;
use tauri::State;

// 向界面返回指定工作区的学习通自动化状态。
#[tauri::command]
pub async fn xxt_automation_status(service: State<'_, Arc<Automation>>, workspace_id: String) -> Result<XxtAutomationStatus> {
    service.status(&workspace_id).await
}
// 接收界面提交的自动化设置变更，返回更新后的状态并记录失败原因。
#[tauri::command]
pub async fn configure_xxt_automation(service: State<'_, Arc<Automation>>, patch: XxtAutomationPatch, workspace_id: String) -> Result<XxtAutomationStatus> {
    let result = service.configure(&workspace_id, AutomationSettingsUpdate::Patch(patch)).await;
    if let Err(e) = &result { service.record_error(e.clone()); }
    result
}
// 在 Android 发起系统通知权限申请，然后刷新并返回当前工作区的自动化状态。
#[tauri::command]
pub async fn request_xxt_notification_permission(service: State<'_, Arc<Automation>>) -> Result<XxtAutomationStatus> {
    let workspace_id = service.core.workspace.active.read().await.workspace_id().to_owned();
    #[cfg(target_os = "android")]
    crate::android_background::request_notification_permission(&service.app).map_err(|e| { service.record_error(e.clone()); e })?;
    service.initialize().await?;
    service.status(&workspace_id).await
}
// 只允许打开当前平台支持的通知、电池或精确闹钟设置页。
#[tauri::command]
pub async fn open_xxt_automation_settings(service: State<'_, Arc<Automation>>, target: String) -> Result<()> {
    if !matches!(target.as_str(), "notifications" | "battery" | "exact_alarm") { return Err("INVALID_SETTINGS_TARGET".into()); }
    #[cfg(target_os = "android")]
    { crate::android_background::open_settings(&service.app, &target).map_err(|e| { service.record_error(e.clone()); e }) }
    #[cfg(windows)]
    {
        if target != "notifications" { return Err("UNSUPPORTED_SETTINGS_TARGET".into()); }
        use tauri_plugin_opener::OpenerExt;
        service.app.opener().open_url("ms-settings:notifications", None::<&str>).map_err(|e| { let error = e.to_string(); service.record_error(error.clone()); error })
    }
    #[cfg(not(any(windows, target_os = "android")))]
    { let _ = service; Err("UNSUPPORTED_PLATFORM".into()) }
}
// 在 Windows 启用或禁用登录启动，成功后向界面返回新的自动化状态。
#[tauri::command]
pub async fn set_xxt_launch_at_login(service: State<'_, Arc<Automation>>, enabled: bool) -> Result<XxtAutomationStatus> {
    let workspace_id = service.core.workspace.active.read().await.workspace_id().to_owned();
    #[cfg(windows)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let manager = service.app.autolaunch();
        let result = if enabled { manager.enable() } else { manager.disable() };
        if let Err(e) = result { service.record_error(e.to_string()); return Err(e.to_string()); }
        service.status(&workspace_id).await
    }
    #[cfg(not(windows))]
    { let _ = (service, enabled, workspace_id); Err("UNSUPPORTED_PLATFORM".into()) }
}
