// SPDX-License-Identifier: AGPL-3.0-or-later
// 前台与系统回调共用的后台核心：按规范化目录复用工作区、学习通与提醒运行时。
// 全局执行器和提醒平台只初始化一次；无界面打开时由调用者决定是否允许创建存储。
//! One executor and one workspace/sync/reminder core for UI and native callbacks.
use crate::{native_storage::{NativeStorage, SecureVault}, reminders::{ReminderPlatform, ReminderRuntime}, workspace_runtime::WorkspaceRuntime, xxt_sync::XxtSync};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, OnceLock}};
use tokio::sync::Mutex;

pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("planner-native").build().expect("Unable to start native executor"))
}

static PLATFORM: OnceLock<Arc<dyn ReminderPlatform>> = OnceLock::new();
pub fn install_reminder_platform(platform: Arc<dyn ReminderPlatform>) -> Result<(), String> {
    // Re-entering through JNI retains the application-context adapter already installed.
    let _ = PLATFORM.get_or_init(|| platform);
    Ok(())
}

pub struct BackgroundCore {
    pub workspace: Arc<WorkspaceRuntime>,
    pub xxt: Arc<XxtSync>,
    pub reminders: Arc<ReminderRuntime>,
}

pub async fn get_or_open(config_root: PathBuf, storage: Arc<dyn NativeStorage>, allow_create: bool) -> Result<Arc<BackgroundCore>, String> {
    static CORES: OnceLock<Mutex<HashMap<PathBuf, Arc<BackgroundCore>>>> = OnceLock::new();
    let workspace = WorkspaceRuntime::get_or_open(config_root, storage.clone(), allow_create).await?;
    let mut cores = CORES.get_or_init(|| Mutex::new(HashMap::new())).lock().await;
    if let Some(core) = cores.get(&workspace.config_root) { return Ok(core.clone()); }
    let platform = PLATFORM.get().cloned().ok_or("REMINDER_PLATFORM_NOT_INITIALIZED")?;
    let xxt = XxtSync::new(workspace.clone(), SecureVault::new(workspace.root.clone(), storage));
    let reminders = Arc::new(ReminderRuntime::new(workspace.clone(), platform));
    let core = Arc::new(BackgroundCore { workspace, xxt, reminders });
    cores.insert(core.workspace.config_root.clone(), core.clone());
    Ok(core)
}
