// 工作区与教务 IPC 命令适配：转接状态读取、提交、导入、记录包和隔离窗口操作。
// 保留平台分支和既有锁范围，业务写入成功后刷新自动化，校验仍由原有核心负责。
use crate::{runtime::{AppState,RecoveryPreview},model::{Command,ImportDraft,ImportPreview,Workspace}};
use std::sync::Arc;
use tauri::State;
type App<'a> = State<'a,Arc<AppState>>;
// 工作区标识为空时读取当前工作区，否则校验标识后再加载。
#[tauri::command]
pub(super) async fn load_workspace(state:App<'_>,workspace_id:String)->Result<Workspace,String>{
    if workspace_id.is_empty(){state.current().await}else{let _op=state.workspace.operation.lock().await;state.expected(&workspace_id).await?.load_workspace(&workspace_id).await.map_err(|e|e.to_string())}
}
// 列出当前存储根目录下可用的工作区标识。
#[tauri::command]
pub(super) async fn list_workspaces(state:App<'_>)->Result<Vec<String>,String>{state.list().await}
// 切换到指定工作区，并刷新与当前工作区绑定的自动化。
#[tauri::command]
pub(super) async fn switch_workspace(app:tauri::AppHandle,state:App<'_>,workspace_id:String)->Result<Workspace,String>{let workspace=state.switch(&workspace_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
// 读取用户设置的全局工作区根目录，未设置时返回空值。
#[tauri::command]
pub(super) fn load_global_workspace_root(state:App<'_>)->Result<Option<String>,String>{state.global_root()}
// 保存新的全局工作区根目录，并返回生效的路径。
#[tauri::command]
pub(super) async fn set_global_workspace_root(state:App<'_>,path:String)->Result<String,String>{state.set_global_root(path).await}
// 在桌面打开目录选择器并返回本地文件系统路径；Android 不支持此入口。
#[tauri::command]
pub(super) async fn choose_workspace_root(app:tauri::AppHandle)->Result<Option<String>,String>{
    #[cfg(target_os="android")]
    {let _=app;Err("WORKSPACE_DIRECTORY_PICKER_UNSUPPORTED_ANDROID_LOCAL_FILESYSTEM_REQUIRED".into())}
    #[cfg(not(target_os="android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        tauri::async_runtime::spawn_blocking(move||{
            app.dialog().file().blocking_pick_folder().map(|path|path.into_path().map_err(|_|"WORKSPACE_DIRECTORY_LOCAL_FILESYSTEM_REQUIRED".to_owned()).and_then(|path|path.into_os_string().into_string().map_err(|_|"WORKSPACE_DIRECTORY_INVALID_PATH".to_owned()))).transpose()
        }).await.map_err(|_|"WORKSPACE_DIRECTORY_PICKER_FAILED".to_owned())?
    }
}
// 从存储重新读取当前工作区，而不切换工作区。
#[tauri::command]
pub(super) async fn reload_workspace(state:App<'_>)->Result<Workspace,String>{state.reload_current_workspace().await}
// 校验工作区版本与本地编辑权限后提交变更，再刷新自动化。
#[tauri::command]
pub(super) async fn commit(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
    let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
    if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
    let result=store.commit(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
}
// 按预期版本应用冲突解决操作，同时保留对同步来源记录的编辑限制。
#[tauri::command]
pub(super) async fn resolve_conflict(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
    let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
    if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
    let result=store.resolve_conflict(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
}
// 拒绝以文件导入学习通记录，并为允许的导入操作生成预览。
#[tauri::command]
pub(super) async fn preview_import(state:App<'_>,draft:ImportDraft)->Result<ImportPreview,String>{
    let _op=state.workspace.operation.lock().await;
    let store=state.expected(&draft.workspace_id).await?;
    let local=store.load_workspace(&draft.workspace_id).await.map_err(|e|e.to_string())?;
    let local=crate::sync::snapshot::SyncSnapshot::from_workspace(&local).map_err(|e|e.to_string())?;
    let safe=local.without_xxt();
    let learning:std::collections::HashSet<_>=local.entities().iter().filter(|e|safe.entities().iter().all(|s|s.id!=e.id)).map(|e|e.id.as_str()).collect();
    if draft.generation.starts_with("calendar-share:") && draft.commands.iter().any(|c|!matches!(c.kind,crate::model::EntityKind::Semester|crate::model::EntityKind::Course|crate::model::EntityKind::CourseException)){return Err("LEARNING_RECORD_FILE_IMPORT_FORBIDDEN".into());}
    if draft.commands.iter().any(|c| c.id.starts_with("xxt-")
        || learning.contains(c.id.as_str())
        || c.payload.as_ref().is_some_and(|p|p["platform"]=="xxt" || p["source"]=="xxt" || p["sourceId"].as_str().is_some_and(|id|id.starts_with("xxt-") || learning.contains(id))
            || p["legacyEventType"]=="xxt" || p["eventType"]=="xxt")) {
        return Err("LEARNING_RECORD_FILE_IMPORT_FORBIDDEN".into());
    }
    store.preview_import(draft).await.map_err(|e|e.to_string())
}
// 应用指定工作区中已生成的导入预览，再刷新自动化。
#[tauri::command]
pub(super) async fn apply_import(app:tauri::AppHandle,state:App<'_>,workspace_id:String,preview_id:String)->Result<Workspace,String>{let value=state.apply_import(&workspace_id,&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(value)}
// 把当前工作区导出为可供备份的 JSON 数据。
#[tauri::command]
pub(super) async fn export_backup(state:App<'_>)->Result<serde_json::Value,String>{state.export().await}
// 读取可用备份的恢复预览，不覆盖当前工作区。
#[tauri::command]
pub(super) async fn preview_backup(state:App<'_>)->Result<Option<RecoveryPreview>,String>{state.preview_backup().await}
// 按用户确认的预览恢复备份，并刷新恢复后的自动化安排。
#[tauri::command]
pub(super) async fn restore_backup(app:tauri::AppHandle,state:App<'_>,preview_id:String)->Result<Workspace,String>{let workspace=state.apply_backup(&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
// 从桌面教务窗口提取课表候选，交给导入界面预览。
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn capture_school(app:tauri::AppHandle)->Result<crate::school_import::SchoolCapture,String>{crate::school_import::capture_school(app).await}
// 按所选学校、入口及适配配置打开桌面教务导入窗口。
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<crate::school_import::SchoolProtocol>,adapter_id:Option<String>)->Result<(),String>{crate::school_import::open_school_import(app,school_key,entry_url,protocol,adapter_id).await}
// 解析随应用打包的适配脚本，交给 Android 原生窗口打开教务入口。
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<String>,adapter_id:Option<String>)->Result<(),String>{
    use tauri_plugin_local_platform::LocalPlatformExt;
    let adapter_script=adapter_id.as_deref().map(|id|crate::school_adapter_resources::script(id).map(str::to_owned).ok_or("SCHOOL_ADAPTER_NOT_FOUND".to_owned())).transpose()?;
    let entry_url=entry_url.or_else(||(school_key=="ncst").then(||"https://xjw1.ncst.edu.cn/student/courseSelect/courseSelectResult/index".to_owned()));
    app.local_platform().open_school_import(school_key,entry_url,protocol,adapter_id,adapter_script,include_str!("../school_adapter_host.js"))
}
// 将桌面教务窗口导航到已知课表页，并等待页面可读取。
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::navigate_school_import(app).await}
// 关闭桌面教务导入界面并将焦点交还主窗口。
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) fn close_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::close_school_import(app)}
// 在阻塞任务中读取 Android 教务窗口的课表结果，再转成 JSON。
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn capture_school(app:tauri::AppHandle)->Result<serde_json::Value,String>{
    use tauri_plugin_local_platform::LocalPlatformExt;
    tauri::async_runtime::spawn_blocking(move||{let capture=app.local_platform().capture_school()?;serde_json::to_value(capture).map_err(|e|e.to_string())}).await.map_err(|e|e.to_string())?
}
// 请 Android 原生教务界面跳转到课表页。
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().navigate_school_import()}
// 通知 Android 原生层关闭教务导入界面。
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn close_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().close_school_import()}
