// 原生自动化协调器：结合学习通授权、工作区设置和系统能力管理后台读取与提醒唤醒。
// 共享后台核心并发布刷新事件；切换工作区时校验代次，避免旧任务更新新工作区状态。
use crate::{background_runtime::BackgroundCore, local_store::reminders::XxtAutomationSettings, workspace_runtime::WorkspaceRuntime, xxt_sync::{XxtSync, XxtStatus, BackgroundGrant, AutomationSettingsUpdate}};
use chrono::Utc;
use serde::Serialize;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use tauri::{Emitter, Manager};
pub(crate) mod commands;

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
// 在工作区操作锁内核对标识和代次，拒绝切换前读到的状态。
async fn check_workspace(workspace: &WorkspaceRuntime, workspace_id: &str, generation: u64) -> Result<()> {
    let _operation = workspace.operation.lock().await;
    workspace.expected(workspace_id).await?;
    if workspace.generation() != generation { return Err("WORKSPACE_MISMATCH".into()); }
    Ok(())
}
// 读取工作区设置、后台授权和学习通状态，返回前复核工作区未切换。
async fn local_automation_state(workspace: &WorkspaceRuntime, xxt: &XxtSync, workspace_id: &str) -> Result<LocalAutomationState> {
    let (store, generation) = {
        let _operation = workspace.operation.lock().await;
        (workspace.expected(workspace_id).await?, workspace.generation())
    };
    // 进入 XxtSync 时不能持有 operation 锁：它先获取 inner，再获取 operation。
    let settings = store.load_xxt_automation_settings().await.map_err(|e| e.to_string())?;
    let grant = if settings.background_enabled { xxt.authorized_grant().await? } else { None };
    let source_status = xxt.status().await?;
    check_workspace(workspace, workspace_id, generation).await?;
    Ok(LocalAutomationState { generation, settings, grant, source_status })
}
impl Automation {
    // 创建共享的自动化协调器，初始不隐藏主窗口，也未启动监听循环。
    pub fn new(core: Arc<BackgroundCore>, app: tauri::AppHandle) -> Arc<Self> {
        Arc::new(Self { core, app, hidden: AtomicBool::new(false), started: AtomicBool::new(false), stopped: AtomicBool::new(false), running: AtomicBool::new(false), observation: Mutex::new(Observation::default()), schedule: tokio::sync::Mutex::new(None), refresh_lock: tokio::sync::Mutex::new(()), changed: tokio::sync::Notify::new() })
    }
    // 告知主窗口关闭时能否隐藏到后台而不是退出。
    pub fn should_hide_main(&self) -> bool { self.hidden.load(Ordering::SeqCst) }
    // 初始化自动化调度；失败时保留错误供状态查询。
    pub async fn initialize(&self) -> Result<()> {
        let result = self.refresh_inner().await;
        if let Err(e) = &result { self.record_error(e.clone()); }
        result
    }
    // 记下最近一次自动化错误，供界面之后查询。
    pub fn record_error(&self, error: String) { self.observation.lock().unwrap_or_else(|e| e.into_inner()).last_error = Some(error); }
    // 通知监听循环退出，取消学习通读取并恢复主窗口的正常关闭行为。
    pub fn stop(&self) { self.stopped.store(true, Ordering::SeqCst); self.hidden.store(false, Ordering::SeqCst); self.core.xxt.cancel(); self.changed.notify_one(); }
    // 启动唯一的监听循环，在计时器、工作区变化或提醒到期时更新后台作业。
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
                // 投递本地提醒不等待网络请求。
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
    // 发起一次手动或自动读取，拒绝并发请求，并通过事件报告同步结果。
    async fn run(&self, automatic: bool) -> Result<()> {
        if self.stopped.load(Ordering::SeqCst) { return Err("后台运行已停止".into()); }
        if self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return Err("学习通正在同步".into()); }
        struct Running<'a>(&'a AtomicBool);
        // 读取结束或提前退出时，释放运行标志，允许下一次读取。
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
    // 为托盘的立即读取操作发起一次手动同步，结果由事件通知界面。
    pub async fn read_now(&self) { let _ = self.run(false).await; }
    // 切换当前工作区的后台读取开关，并按新设置刷新调度。
    pub async fn toggle_background(&self) -> Result<()> {
        let id = self.core.workspace.active.read().await.workspace_id().to_owned();
        self.configure(&id, AutomationSettingsUpdate::ToggleBackground).await.map(|_| ())
    }
    // 保存工作区自动化设置，按需打开精确闹钟授权页，再返回刷新后的状态。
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
    // 串行核对后台授权和目标调度，更新窗口隐藏状态并重算提醒。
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
    // 汇总指定工作区的设置、系统权限和运行记录，返回前再次确认工作区未切换。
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

// 在 Windows 等待最近提醒到期或调度变化；其他系统不使用此唤醒分支。
async fn reminder_wakeup() {
    #[cfg(windows)]
    {
        let changed = crate::desktop_background::reminder_wake().notified();
        tokio::pin!(changed);
        // 先注册变更通知，再读取唤醒时间，避免漏掉更新。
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
// 按开关、授权、系统限制、运行中的优先顺序得出后台状态。
fn background_state(enabled: bool, grant: bool, running: bool, restricted: bool) -> &'static str {
    if !enabled { "disabled" } else if !grant { "needs_login" } else if restricted { "restricted" } else if running { "running" } else { "scheduled" }
}
// 从应用状态取得自动化服务，刷新调度并记录失败原因。
pub async fn refresh(app: &tauri::AppHandle) -> Result<()> {
    let service = app.try_state::<Arc<Automation>>().ok_or("AUTOMATION_NOT_INITIALIZED")?;
    let result = service.refresh_inner().await;
    if let Err(e) = &result { service.record_error(e.clone()); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    // 验证关闭开关优先于其他后台状态，且开启后没有授权就必须登录。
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
    // 在读取凭据期间切换到另一工作区，验证旧查询被拒绝、新工作区状态不受污染。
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
    // 验证即使选回同一工作区，只要代次变化也会拒绝正在读取的旧状态。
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
