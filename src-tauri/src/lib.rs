// 原生库模块入口：公开领域、存储和平台能力，并按特性编译界面或后台模块。
// 桌面特性下的启动委托 shell 装配，核心存储仍可在无界面配置中使用。
pub mod app_updates;
pub mod notifications;
pub mod holidays;
pub mod local_store;
pub mod model;
pub mod sync;
pub mod backup;
#[cfg(feature="desktop")]
pub mod platform;
#[cfg(feature="desktop")]
pub mod runtime;
pub mod timetable_share;
#[cfg(feature="desktop")]
pub mod school_import;
#[cfg(feature="desktop")]
pub mod school_adapter;
#[cfg(feature="desktop")]
pub mod school_adapter_resources;
pub mod xxt_auth;
pub mod xxt_client;
mod xxt_diagnostics;
pub mod xxt_exam;
pub mod xxt_sync;
pub mod xxt_progress;
pub mod xxt_reconciliation;
pub mod native_storage;
pub mod workspace_runtime;
pub mod background_runtime;
pub mod reminders;
pub mod widgets;
#[cfg(feature="desktop")]
pub mod xxt_commands;
#[cfg(feature="desktop")]
pub mod automation;
#[cfg(all(feature="desktop",windows))]
pub mod desktop_background;
#[cfg(target_os="android")]
pub mod android_background;

#[cfg(feature="desktop")]
mod shell;
// 暴露库的启动函数，供桌面可执行文件和 Tauri 移动端调用。
#[cfg(feature="desktop")]
#[cfg_attr(mobile,tauri::mobile_entry_point)]
pub fn run(){shell::run();}
