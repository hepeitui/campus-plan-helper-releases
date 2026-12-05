use crate::{background_runtime::BackgroundCore, local_store::reminders::{XxtAutomationSettings, XxtAutomationPatch}, workspace_runtime::WorkspaceRuntime, xxt_sync::{XxtSync, XxtStatus, BackgroundGrant, AutomationSettingsUpdate}};
use chrono::Utc;
use serde::Serialize;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use tauri::{Emitter, Manager, State};

type Result<T, E = String> = std::result::Result<T, E>;
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XxtAutomationStatus {
    pub settings: XxtAutomationSettings,
    pub background_state: String,
    pub notification_permission: String,
    pub exact_alarm_permission: String,
    pub launch_at_login: bool,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_error: Option<String>,
}
#[derive(Default)]
struct Observation { last_error: Option<String> }
pub struct Automation {
    core: Arc<BackgroundCore>, app: tauri::AppHandle,
    hidden: AtomicBool, started: AtomicBool, stopped: AtomicBool, running: AtomicBool,
    observation: Mutex<Observation>,
    schedule: tokio::sync::Mutex<Option<Option<(String, String, u64)>>>,
    refresh_lock: tokio::sync::Mutex<()>,
    changed: tokio::sync::Notify,
}
struct LocalAutomationState {
    generation: u64,
    settings: XxtAutomationSettings,
    grant: Option<BackgroundGrant>,
    source_status: XxtStatus,
}
async fn check_workspace(workspace: &WorkspaceRuntime, workspace_id: &str, generation: u64) -> Result<()> {
    let _operation = workspace.operation.lock().await;
    workspace.expected(workspace_id).await?;
    if workspace.generation() != generation { return Err("WORKSPACE_MISMATCH".into()); }
    Ok(())
}
async fn local_automation_state(workspace: &WorkspaceRuntime, xxt: &XxtSync, workspace_id: &str) -> Result<LocalAutomationState> {
    let (store, generation) = {
        let _operation = workspace.operation.lock().await;
        (workspace.expected(workspace_id).await?, workspace.generation())
    };
    // Never hold operation while entering XxtSync: its lock order is inner → operation.
    let settings = store.load_xxt_automation_settings().await.map_err(|e| e.to_string())?;
    let grant = if settings.background_enabled { xxt.authorized_grant().await? } else { None };
    let source_status = xxt.status().await?;
    check_workspace(workspace, workspace_id, generation).await?;
    Ok(LocalAutomationState { generation, settings, grant, source_status })
}
impl Automation {
    pub fn new(core: Arc<BackgroundCore>, app: tauri::AppHandle) -> Arc<Self> {
        Arc::new(Self { core, app, hidden: AtomicBool::new(false), started: AtomicBool::new(false), stopped: AtomicBool::new(false), running: AtomicBool::new(false), observation: Mutex::new(Observation::default()), schedule: tokio::sync::Mutex::new(None), refresh_lock: tokio::sync::Mutex::new(()), changed: tokio::sync::Notify::new() })
    }
    pub fn should_hide_main(&self) -> bool { self.hidden.load(Ordering::SeqCst) }
    pub async fn initialize(&self) -> Result<()> {
        let result = self.refresh_inner().await;
        if let Err(e) = &result { self.record_error(e.clone()); }
        result
    }
    pub fn record_error(&self, error: String) { self.observation.lock().unwrap_or_else(|e| e.into_inner()).last_error = Some(error); }
    pub fn stop(&self) { self.stopped.store(true, Ordering::SeqCst); self.hidden.store(false, Ordering::SeqCst); self.core.xxt.cancel(); self.changed.notify_one(); }
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) { return; }
        let service = self.clone();
        crate::background_runtime::runtime().spawn(async move {
            let mut timer = tokio::time::interval(std::time::Duration::from_secs(15));
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut workspace_changes = service.core.workspace.subscribe();
            let mut previous: Option<String> = None;
            loop {
                tokio::select! { _ = timer.tick() => {}, _ = workspace_changes.changed() => {}, _ = service.changed.notified() => {}, _ = reminder_wakeup() => {} }
                if service.stopped.load(Ordering::SeqCst) { break; }
                let current = service.core.workspace.active.read().await.workspace_id().to_owned();
                if previous.as_ref().is_some_and(|id| id != &current) {
                    service.core.xxt.cancel();
                    if let Some(old) = &previous { if let Err(e) = service.core.reminders.cancel_workspace(old).await { service.record_error(e); } }
                }
                previous = Some(current.clone());
                if let Err(e) = service.refresh_inner().await { service.record_error(e); }
                // Local reminder delivery never waits for network requests.
                if let Err(e) = service.core.reminders.fire_due(&current, Utc::now()).await { service.record_error(e); }
                #[cfg(windows)]
                {
                    match service.core.xxt.auto_due().await {
                        Ok(true) => {
                            let reader = service.clone();
                            crate::background_runtime::runtime().spawn(async move { let _ = reader.run(true).await; });
                        }
                        Ok(false) => {}, Err(e) => service.record_error(e),
                    }
                }
            }
        });
    }
    async fn run(&self, automatic: bool) -> Result<()> {
        if self.stopped.load(Ordering::SeqCst) { return Err("后台运行已停止".into()); }
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("学习通正在同步".into()); }
        struct Running<'a>(&'a AtomicBool);
        impl Drop for Running<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
        let _running = Running(&self.running);
        match self.core.xxt.now(automatic,None).await {
            Ok(update) => {
                if let Err(e) = self.app.emit("xxt-sync-updated", &update) { self.record_error(e.to_string()); }
                if let Err(e) = self.refresh_inner().await { self.record_error(e); }
                Ok(())
            }
            Err(error) => { self.record_error(error.clone()); let _ = self.app.emit("xxt-sync-error", &error); Err(error) }
        }
    }
    pub async fn read_now(&self) { let _ = self.run(false).await; }
    pub async fn toggle_background(&self) -> Result<()> {
        let id = self.core.workspace.active.read().await.workspace_id().to_owned();
        self.configure(&id, AutomationSettingsUpdate::ToggleBackground).await.map(|_| ())
    }
    async fn configure(&self, id: &str, update: AutomationSettingsUpdate) -> Result<XxtAutomationStatus> {
        let (previous, settings) = self.core.xxt.update_automation_settings(id, update, cfg!(target_os = "android")).await?;
        #[cfg(not(target_os = "android"))]
        let _ = previous;
        if !settings.background_enabled { self.core.xxt.cancel(); }
        #[cfg(target_os = "android")]
        let request_exact = settings.exact_reminders_enabled && !previous.exact_reminders_enabled;
        #[cfg(target_os = "android")]
        if request_exact {
            let (_, permission, _) = crate::android_background::automation_permissions()?;
            if permission != "granted" { crate::android_background::open_settings(&self.app, "exact_alarm")?; }
        }
        self.refresh_inner().await?;
        self.status(id).await
    }
    async fn refresh_inner(&self) -> Result<()> {
        let _serial = self.refresh_lock.lock().await;
        let id = self.core.workspace.active.read().await.workspace_id().to_owned();
        let settings = self.core.reminders.load(&id).await?;
        let grant = self.core.xxt.background_grant().await?;
        let enabled = settings.background_enabled && grant.is_some();
        self.hidden.store(enabled && !self.stopped.load(Ordering::SeqCst), Ordering::SeqCst);
        let desired = if enabled { grant.map(|g| (g.workspace_id, g.grant_id, g.interval_minutes)) } else { None };
        let mut scheduled = self.schedule.lock().await;
        if scheduled.as_ref() != Some(&desired) {
            self.core.xxt.cancel();
            #[cfg(target_os = "android")]
            match &desired {
                Some((workspace, grant, minutes)) => crate::android_background::schedule_background(workspace, grant, *minutes)?,
                None => crate::android_background::cancel_background()?,
            }
            *scheduled = Some(desired);
        }
        self.core.reminders.reconcile(&id, Utc::now()).await
    }
    async fn status(&self, workspace_id: &str) -> Result<XxtAutomationStatus> {
        let LocalAutomationState { generation, settings, grant, source_status } =
            local_automation_state(&self.core.workspace, &self.core.xxt, workspace_id).await?;
        #[cfg(target_os = "android")]
        let (notification, exact, restriction) = crate::android_background::automation_permissions()?;
        #[cfg(not(target_os = "android"))]
        let (notification, exact, restriction) = ("unknown".to_owned(), "not_applicable".to_owned(), String::new());
        #[cfg(windows)]
        let launch_at_login = {
            use tauri_plugin_autostart::ManagerExt;
            self.app.autolaunch().is_enabled().map_err(|e| e.to_string())?
        };
        #[cfg(not(windows))]
        let launch_at_login = false;
        check_workspace(&self.core.workspace, workspace_id, generation).await?;
        let background_state = background_state(settings.background_enabled, grant.is_some(), self.running.load(Ordering::SeqCst), restriction == "restricted").into();
        let observed = self.observation.lock().unwrap_or_else(|e| e.into_inner());
        Ok(XxtAutomationStatus { next_run_at: if settings.background_enabled { grant.and_then(|g| g.next_run_at) } else { None }, settings, background_state, notification_permission: notification, exact_alarm_permission: exact, launch_at_login, last_run_at: self.core.xxt.last_run_at(), last_error: observed.last_error.clone().or(source_status.last_error) })
    }
}

async fn reminder_wakeup() {
    #[cfg(windows)]
    {
        let changed = crate::desktop_background::reminder_wake().notified();
        tokio::pin!(changed);
        // Register the notification before reading the deadline, avoiding a lost update.
        changed.as_mut().enable();
        let delay = crate::desktop_background::next_reminder()
            .map(|at| (at - Utc::now()).to_std().unwrap_or_default());
        match delay {
            Some(delay) => { tokio::select! { _ = &mut changed => {}, _ = tokio::time::sleep(delay) => {} } }
            None => changed.await,
        }
    }
    #[cfg(not(windows))]
    std::future::pending::<()>().await;
}
fn background_state(enabled: bool, grant: bool, running: bool, restricted: bool) -> &'static str {
    if !enabled { "disabled" } else if !grant { "needs_login" } else if restricted { "restricted" } else if running { "running" } else { "scheduled" }
}
pub async fn refresh(app: &tauri::AppHandle) -> Result<()> {
    let service = app.try_state::<Arc<Automation>>().ok_or("AUTOMATION_NOT_INITIALIZED")?;
    let result = service.refresh_inner().await;
    if let Err(e) = &result { service.record_error(e.clone()); }
    result
}
#[tauri::command]
pub async fn xxt_automation_status(service: State<'_, Arc<Automation>>, workspace_id: String) -> Result<XxtAutomationStatus> {
    service.status(&workspace_id).await
}
#[tauri::command]
pub async fn configure_xxt_automation(service: State<'_, Arc<Automation>>, patch: XxtAutomationPatch, workspace_id: String) -> Result<XxtAutomationStatus> {
    let result = service.configure(&workspace_id, AutomationSettingsUpdate::Patch(patch)).await;
    if let Err(e) = &result { service.record_error(e.clone()); }
    result
}
#[tauri::command]
pub async fn request_xxt_notification_permission(service: State<'_, Arc<Automation>>) -> Result<XxtAutomationStatus> {
    let workspace_id = service.core.workspace.active.read().await.workspace_id().to_owned();
    #[cfg(target_os = "android")]
    crate::android_background::request_notification_permission(&service.app).map_err(|e| { service.record_error(e.clone()); e })?;
    service.initialize().await?;
    service.status(&workspace_id).await
}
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_requires_grant_and_preserves_disabled_precedence() {
        assert_eq!(background_state(false, false, true, true), "disabled");
        assert_eq!(background_state(true, false, false, false), "needs_login");
        assert_eq!(background_state(true, true, true, false), "running");
        assert_eq!(background_state(true, true, false, true), "restricted");
        assert_eq!(background_state(true, true, false, false), "scheduled");
    }
}


#[cfg(test)]
mod workspace_settings_tests {
    use super::*;
    use crate::xxt_sync::automation_settings_tests::fixture;
    #[tokio::test]
    async fn status_rejects_workspace_switch_during_vault_read() {
        let (_directory, workspace, storage, xxt) = fixture().await;
        let a = workspace.active.read().await.clone();
        let b = workspace.store(&uuid::Uuid::new_v4().to_string(), true).await.unwrap();
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        *storage.load_barrier.lock().unwrap() = Some((entered, blocked));
        let read = {
            let workspace = workspace.clone();
            let xxt = xxt.clone();
            let id = a.workspace_id().to_owned();
            tokio::spawn(async move { local_automation_state(&workspace, &xxt, &id).await })
        };
        waiting.await.unwrap();
        {
            let _operation = workspace.operation.lock().await;
            workspace.select_locked(b.clone()).await.unwrap();
        }
        release.send(()).unwrap();
        assert!(matches!(read.await.unwrap(), Err(error) if error == "WORKSPACE_MISMATCH"));
        let current = local_automation_state(&workspace, &xxt, b.workspace_id()).await.unwrap();
        assert_eq!(current.settings, XxtAutomationSettings::default());
        assert!(!current.source_status.connected);
        assert!(local_automation_state(&workspace, &xxt, a.workspace_id()).await.is_err());
    }
    #[tokio::test]
    async fn status_rejects_same_workspace_generation_change_during_read() {
        let (_directory, workspace, storage, xxt) = fixture().await;
        let a = workspace.active.read().await.clone();
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        *storage.load_barrier.lock().unwrap() = Some((entered, blocked));
        let read = {
            let workspace = workspace.clone();
            let xxt = xxt.clone();
            let id = a.workspace_id().to_owned();
            tokio::spawn(async move { local_automation_state(&workspace, &xxt, &id).await })
        };
        waiting.await.unwrap();
        {
            let _operation = workspace.operation.lock().await;
            workspace.select_locked(a.clone()).await.unwrap();
        }
        release.send(()).unwrap();
        assert!(matches!(read.await.unwrap(), Err(error) if error == "WORKSPACE_MISMATCH"));
    }
}
