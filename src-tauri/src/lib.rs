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
mod shell {
    use crate::{runtime::{AppState,RecoveryPreview},model::{Command,ImportDraft,ImportPreview,Workspace}};
    use std::sync::Arc;
    use tauri::{Manager,State};
    type App<'a> = State<'a,Arc<AppState>>;
    #[tauri::command]
    async fn load_workspace(state:App<'_>,workspace_id:String)->Result<Workspace,String>{
        if workspace_id.is_empty(){state.current().await}else{let _op=state.workspace.operation.lock().await;state.expected(&workspace_id).await?.load_workspace(&workspace_id).await.map_err(|e|e.to_string())}
    }
    #[tauri::command]
    async fn list_workspaces(state:App<'_>)->Result<Vec<String>,String>{state.list().await}
    #[tauri::command]
    async fn switch_workspace(app:tauri::AppHandle,state:App<'_>,workspace_id:String)->Result<Workspace,String>{let workspace=state.switch(&workspace_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
    #[tauri::command]
    fn load_global_workspace_root(state:App<'_>)->Result<Option<String>,String>{state.global_root()}
    #[tauri::command]
    async fn set_global_workspace_root(state:App<'_>,path:String)->Result<String,String>{state.set_global_root(path).await}
    #[tauri::command]
    async fn choose_workspace_root(app:tauri::AppHandle)->Result<Option<String>,String>{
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
    async fn reload_workspace(state:App<'_>)->Result<Workspace,String>{state.reload_current_workspace().await}
    #[tauri::command]
    async fn commit(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
        let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
        if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
        let result=store.commit(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
    }
    #[tauri::command]
    async fn resolve_conflict(app:tauri::AppHandle,state:App<'_>,workspace_id:String,command:Command,expected_revision:u64)->Result<Workspace,String>{
        let _op=state.workspace.operation.lock().await;let store=state.expected(&workspace_id).await?;let current=store.load_workspace(&workspace_id).await.map_err(|e|e.to_string())?;
        if !crate::sync::snapshot::SyncSnapshot::from_workspace(&current).map_err(|e|e.to_string())?.permits_local_edit(&command){return Err("LEARNING_PROVENANCE_EDIT_FORBIDDEN".into());}
        let result=store.resolve_conflict(command,expected_revision).await.map_err(|e|e.to_string())?;state.workspace.invalidate();drop(_op);let _=crate::automation::refresh(&app).await;Ok(result)
    }
    #[tauri::command]
    async fn preview_import(state:App<'_>,draft:ImportDraft)->Result<ImportPreview,String>{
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
    async fn apply_import(app:tauri::AppHandle,state:App<'_>,workspace_id:String,preview_id:String)->Result<Workspace,String>{let value=state.apply_import(&workspace_id,&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(value)}
    #[tauri::command]
    async fn export_backup(state:App<'_>)->Result<serde_json::Value,String>{state.export().await}
    #[tauri::command]
    async fn preview_backup(state:App<'_>)->Result<Option<RecoveryPreview>,String>{state.preview_backup().await}
    #[tauri::command]
    async fn restore_backup(app:tauri::AppHandle,state:App<'_>,preview_id:String)->Result<Workspace,String>{let workspace=state.apply_backup(&preview_id).await?;let _=crate::automation::refresh(&app).await;Ok(workspace)}
    #[cfg(not(target_os="android"))]
    #[tauri::command]
    async fn capture_school(app:tauri::AppHandle)->Result<crate::school_import::SchoolCapture,String>{crate::school_import::capture_school(app).await}
    #[cfg(not(target_os="android"))]
    #[tauri::command]
    async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<crate::school_import::SchoolProtocol>,adapter_id:Option<String>)->Result<(),String>{crate::school_import::open_school_import(app,school_key,entry_url,protocol,adapter_id).await}
    #[cfg(target_os="android")]
    #[tauri::command]
    async fn open_school_import(app:tauri::AppHandle,school_key:String,entry_url:Option<String>,protocol:Option<String>,adapter_id:Option<String>)->Result<(),String>{
        use tauri_plugin_local_platform::LocalPlatformExt;
        let adapter_script=adapter_id.as_deref().map(|id|crate::school_adapter_resources::script(id).map(str::to_owned).ok_or("SCHOOL_ADAPTER_NOT_FOUND".to_owned())).transpose()?;
        let entry_url=entry_url.or_else(||(school_key=="ncst").then(||"https://xjw1.ncst.edu.cn/student/courseSelect/courseSelectResult/index".to_owned()));
        app.local_platform().open_school_import(school_key,entry_url,protocol,adapter_id,adapter_script,include_str!("school_adapter_host.js"))
    }
    #[cfg(not(target_os="android"))]
    #[tauri::command]
    async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::navigate_school_import(app).await}
    #[cfg(not(target_os="android"))]
    #[tauri::command]
    fn close_school_import(app:tauri::AppHandle)->Result<(),String>{crate::school_import::close_school_import(app)}
    #[cfg(target_os="android")]
    #[tauri::command]
    async fn capture_school(app:tauri::AppHandle)->Result<serde_json::Value,String>{
        use tauri_plugin_local_platform::LocalPlatformExt;
        tauri::async_runtime::spawn_blocking(move||{let capture=app.local_platform().capture_school()?;serde_json::to_value(capture).map_err(|e|e.to_string())}).await.map_err(|e|e.to_string())?
    }
    #[cfg(target_os="android")]
    #[tauri::command]
    async fn navigate_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().navigate_school_import()}
    #[cfg(target_os="android")]
    #[tauri::command]
    async fn close_school_import(app:tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().close_school_import()}
    #[tauri::command]
    fn app_update_platform(window:tauri::WebviewWindow)->Result<&'static str,String>{
        crate::app_updates::commands::main(&window)?;
        #[cfg(windows)]
        {Ok(if installed_nsis_directory().is_some(){"windows"}else{"windows-portable"})}
        #[cfg(not(windows))]
        {Ok(if cfg!(target_os="android"){"android"}else{"unsupported"})}
    }
    #[tauri::command]
    fn open_app_release_page(window:tauri::WebviewWindow,app:tauri::AppHandle)->Result<(),String>{
        crate::app_updates::commands::main(&window)?;
        use tauri_plugin_opener::OpenerExt;
        let config=crate::app_updates::Config::parse(&app.config().plugins.0)?;
        app.opener().open_url(config.sources.release_page_url,None::<&str>).map_err(|_|"无法打开官方更新页面".to_owned())
    }
    #[cfg(windows)]
    fn installed_nsis_directory()->Option<std::path::PathBuf>{
        use tauri::utils::{config::BundleType,platform};
        if platform::bundle_type()!=Some(BundleType::Nsis){return None;}
        let key=winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Campus Planner").ok()?;
        let uninstall:String=key.get_value("UninstallString").ok()?;
        let uninstall=std::path::Path::new(uninstall.trim_matches('"'));
        crate::app_updates::installed_directory(uninstall,&std::env::current_exe().ok()?)
    }
    pub fn run(){
        tauri::async_runtime::set(crate::background_runtime::runtime().handle().clone());
        let context=tauri::generate_context!();
        let _update_config=crate::app_updates::Config::parse(&context.config().plugins.0).expect("Invalid application update source or public key");
        let builder=tauri::Builder::default().plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_opener::init());
        #[cfg(windows)]
        let builder=builder.plugin(tauri_plugin_notification::init()).plugin(tauri_plugin_autostart::Builder::new().arg("--background").build());
        #[cfg(windows)]
        let builder=if let Some(directory)=installed_nsis_directory(){
            builder.plugin(tauri_plugin_updater::Builder::new().installer_arg(crate::app_updates::nsis_directory_argument(&directory)).build())
        }else{builder};
        #[cfg(not(target_os="android"))]
        let builder=builder.plugin(tauri_plugin_single_instance::init(|app,args,_|{if !args.iter().any(|arg|arg=="--background"){if let Some(window)=app.get_webview_window("main"){let _=window.show();let _=window.set_focus();}}}));
        #[cfg(target_os="android")]
        let builder=builder.plugin(tauri_plugin_local_platform::init());
        builder.setup(move|app|{
            #[cfg(target_os="android")]
            app.manage(Arc::new(crate::app_updates::Engine::new(_update_config.clone(),Arc::new(crate::app_updates::AndroidPlatform(app.handle().clone())))));
            #[cfg(target_os="android")]
            use tauri_plugin_local_platform::LocalPlatformExt;
            #[cfg(target_os="android")]
            let root=app.local_platform().get_private_root().map_err(std::io::Error::other)?.path;
            #[cfg(not(target_os="android"))]
            let root={
                let app_root=app.path().app_local_data_dir()?;
                let install_root=std::env::current_exe().ok().and_then(|path|path.parent().map(std::path::Path::to_path_buf));
                crate::workspace_runtime::desktop_config_root(install_root.as_deref(),&app_root)
            };
            std::fs::create_dir_all(&root)?;
            #[cfg(windows)]
            {
                crate::desktop_background::install(app.handle()).map_err(std::io::Error::other)?;
                crate::background_runtime::install_reminder_platform(crate::desktop_background::platform()).map_err(std::io::Error::other)?;
            }
            #[cfg(target_os="android")]
            crate::background_runtime::install_reminder_platform(crate::android_background::platform()).map_err(std::io::Error::other)?;
            let state=tauri::async_runtime::block_on(AppState::open(root.clone(),app.handle().clone())).map_err(std::io::Error::other)?;
            let core=tauri::async_runtime::block_on(crate::background_runtime::get_or_open(root,crate::native_storage::default_storage().map_err(std::io::Error::other)?,true)).map_err(std::io::Error::other)?;
            let automation=crate::automation::Automation::new(core.clone(),app.handle().clone());
            app.manage(core.xxt.clone());
            app.manage(automation.clone());
            app.manage(state);
            // Optional scheduling failure must not hide a successfully opened local workspace.
            let _=tauri::async_runtime::block_on(automation.initialize());
            automation.start();
            #[cfg(windows)]
            if std::env::args().any(|arg|arg=="--background") && automation.should_hide_main(){if let Some(window)=app.get_webview_window("main"){let _=window.hide();}}
            Ok(())
        }).on_window_event(|window,event|{
            #[cfg(windows)]
            if window.label()=="main" {if let tauri::WindowEvent::CloseRequested{api,..}=event {if let Some(automation)=window.app_handle().try_state::<Arc<crate::automation::Automation>>(){if automation.should_hide_main(){api.prevent_close();let _=window.hide();}}}}
            if matches!(event,tauri::WindowEvent::Focused(true)){let app=window.app_handle().clone();tauri::async_runtime::spawn(async move{let _=crate::automation::refresh(&app).await;});}
        })
        .invoke_handler(tauri::generate_handler![
            app_update_platform,open_app_release_page,
            crate::app_updates::commands::check_android_app_update,
            crate::app_updates::commands::android_app_update_status,
            crate::app_updates::commands::download_android_app_update,
            crate::app_updates::commands::install_android_app_update,
            crate::app_updates::commands::cancel_android_app_update,
            crate::app_updates::commands::open_android_app_update_install_settings,
            crate::holidays::fetch_holiday_source,
            crate::school_adapter::resolve_school_adapter_interaction,
            crate::xxt_commands::xxt_sync_status,crate::xxt_commands::connect_xxt_sync,crate::xxt_commands::cancel_xxt_login,crate::xxt_commands::cancel_xxt_read,crate::xxt_commands::preview_xxt_sync,crate::xxt_commands::apply_xxt_sync,crate::xxt_commands::configure_xxt_sync,crate::xxt_commands::sync_xxt_now,crate::xxt_commands::disconnect_xxt_sync,
            crate::automation::xxt_automation_status,crate::automation::configure_xxt_automation,crate::automation::request_xxt_notification_permission,crate::automation::open_xxt_automation_settings,crate::automation::set_xxt_launch_at_login,
            load_workspace,list_workspaces,switch_workspace,load_global_workspace_root,set_global_workspace_root,choose_workspace_root,reload_workspace,commit,resolve_conflict,preview_import,apply_import,capture_school,open_school_import,navigate_school_import,close_school_import,export_backup,preview_backup,restore_backup])
        .build(context).expect("Unable to start local application; existing data has not been replaced")
        .run(|app,event|{if matches!(event,tauri::RunEvent::Resumed){let app=app.clone();tauri::async_runtime::spawn(async move{let _=crate::automation::refresh(&app).await;});}});
    }
}
#[cfg(feature="desktop")]
#[cfg_attr(mobile,tauri::mobile_entry_point)]
pub fn run(){shell::run();}
