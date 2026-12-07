// 工作区与教务 IPC 命令适配：转接状态读取、提交、导入、记录包和隔离窗口操作。
// 保留平台分支和既有锁范围，业务写入成功后刷新自动化，校验仍由原有核心负责。
use crate::{runtime::{AppState,RecoveryPreview},model::{Command,ImportDraft,ImportPreview,Workspace}};
use std::sync::Arc;
use tauri::State;
type App<'a> = State<'a,Arc<AppState>>;
#[tauri::command]
pub(super) async fn load_workspace(state:App<'_>,workspace_id:String)->Result<Workspace,String>{
    if workspace_id.is_empty(){state.current().await}else{let _op=state.workspace.operation.lock().await;state.expected(&workspace_id).await?.load_workspace(&workspace_id).await.map_err(|e|e.to_string())}
}
#[tauri::command]
pub(super) async fn list_workspaces(state:App<'_>)->Result<Vec<String>,String>{state.list().await}
#[tauri::command]
pub(super) async fn switch_workspace(app:tauri::AppHandle,state:App<'_>,workspace_id:String)->Result<Workspace,String>{let workspace=state.switch(&workspace_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
#[tauri::command]
pub(super) fn load_global_workspace_root(state:App<'_>)->Result<Option<String>,String>{state.global_root()}
#[tauri::command]
pub(super) async fn set_global_workspace_root(state:App<'_>,path:String)->Result<String,String>{state.set_global_root(path).await}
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
#[tauri::command]
pub(super) async fn reload_workspace(state:App<'_>)->Result<Workspace,String>{state.reload_current_workspace().await}
#[tauri::command]
pub(super) async fn commit(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
    let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
    if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
    let result=store.commit(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
}
#[tauri::command]
pub(super) async fn resolve_conflict(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
    let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
    if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
    let result=store.resolve_conflict(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
}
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
#[tauri::command]
pub(super) async fn apply_import(app:tauri::AppHandle,state:App<'_>,workspace_id:String,preview_id:String)->Result<Workspace,String>{let value=state.apply_import(&workspace_id,&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(value)}
#[tauri::command]
pub(super) async fn export_backup(state:App<'_>)->Result<serde_json::Value,String>{state.export().await}
#[tauri::command]
pub(super) async fn preview_backup(state:App<'_>)->Result<Option<RecoveryPreview>,String>{state.preview_backup().await}
#[tauri::command]
pub(super) async fn restore_backup(app:tauri::AppHandle,state:App<'_>,preview_id:String)->Result<Workspace,String>{let workspace=state.apply_backup(&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn capture_school(app:tauri::AppHandle)->Result<crate::school_import::SchoolCapture,String>{crate::school_import::capture_school(app).await}
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<crate::school_import::SchoolProtocol>,adapter_id:Option<String>)->Result<(),String>{crate::school_import::open_school_import(app,school_key,entry_url,protocol,adapter_id).await}
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<String>,adapter_id:Option<String>)->Result<(),String>{
    use tauri_plugin_local_platform::LocalPlatformExt;
    let adapter_script=adapter_id.as_deref().map(|id|crate::school_adapter_resources::script(id).map(str::to_owned).ok_or("SCHOOL_ADAPTER_NOT_FOUND".to_owned())).transpose()?;
    let entry_url=entry_url.or_else(||(school_key=="ncst").then(||"https://xjw1.ncst.edu.cn/student/courseSelect/courseSelectResult/index".to_owned()));
    app.local_platform().open_school_import(school_key,entry_url,protocol,adapter_id,adapter_script,include_str!("../school_adapter_host.js"))
}
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::navigate_school_import(app).await}
#[cfg(not(target_os="android"))]
#[tauri::command]
pub(super) fn close_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::close_school_import(app)}
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn capture_school(app:tauri::AppHandle)->Result<serde_json::Value,String>{
    use tauri_plugin_local_platform::LocalPlatformExt;
    tauri::async_runtime::spawn_blocking(move||{let capture=app.local_platform().capture_school()?;serde_json::to_value(capture).map_err(|e|e.to_string())}).await.map_err(|e|e.to_string())?
}
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().navigate_school_import()}
#[cfg(target_os="android")]
#[tauri::command]
pub(super) async fn close_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().close_school_import()}
