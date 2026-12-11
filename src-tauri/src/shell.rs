// Tauri 应用装配：按平台安装插件、共享状态、窗口生命周期和唯一 IPC 注册表。
// 启动与恢复事件复用已有后台核心，命令实现留在各自适配模块以避免入口混合业务。
mod commands;

use crate::runtime::AppState;
use std::sync::Arc;
use tauri::Manager;

// 组装 Tauri 插件、共享状态和 IPC 命令，随后运行应用事件循环。
pub fn run(){
    tauri::async_runtime::set(crate::background_runtime::runtime().handle().clone());
    let context=tauri::generate_context!();
    let _update_config=crate::app_updates::Config::parse(&context.config().plugins.0).expect("Invalid application update source or public key");
    let builder=tauri::Builder::default().plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_opener::init());
    #[cfg(windows)]
    let builder=builder.plugin(tauri_plugin_notification::init()).plugin(tauri_plugin_autostart::Builder::new().arg("--background").build());
    #[cfg(windows)]
    let builder=if let Some(directory)=crate::app_updates::commands::installed_nsis_directory(){
        builder.plugin(tauri_plugin_updater::Builder::new().installer_arg(crate::app_updates::nsis_directory_argument(&directory)).build())
    }else{builder};
    // 拦住重复启动；只有非后台启动才显示并聚焦已有的主窗口。
    #[cfg(not(target_os="android"))]
    let builder=builder.plugin(tauri_plugin_single_instance::init(|app,args,_|{if !args.iter().any(|arg|arg=="--background"){if let Some(window)=app.get_webview_window("main"){let _=window.show();let _=window.set_focus();}}}));
    #[cfg(target_os="android")]
    let builder=builder.plugin(tauri_plugin_local_platform::init());
    // 初始化时打开本地工作区和后台核心，并注册应用状态及自动化服务。
    // 紧接的窗口事件回调按设置将关闭变为隐藏，并在窗口重新聚焦时刷新自动化。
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
        // 可选的调度功能即使失败，也不能让用户看不到已成功打开的本地工作区。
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
        crate::app_updates::commands::app_update_platform,crate::app_updates::commands::open_app_release_page,
        crate::app_updates::commands::check_android_app_update,
        crate::app_updates::commands::android_app_update_status,
        crate::app_updates::commands::download_android_app_update,
        crate::app_updates::commands::install_android_app_update,
        crate::app_updates::commands::cancel_android_app_update,
        crate::app_updates::commands::open_android_app_update_install_settings,
        crate::holidays::fetch_holiday_source,
        crate::school_adapter::resolve_school_adapter_interaction,
        crate::xxt_commands::xxt_sync_status,crate::xxt_commands::connect_xxt_sync,crate::xxt_commands::cancel_xxt_login,crate::xxt_commands::cancel_xxt_read,crate::xxt_commands::preview_xxt_sync,crate::xxt_commands::apply_xxt_sync,crate::xxt_commands::configure_xxt_sync,crate::xxt_commands::sync_xxt_now,crate::xxt_commands::disconnect_xxt_sync,
        crate::automation::commands::xxt_automation_status,crate::automation::commands::configure_xxt_automation,crate::automation::commands::request_xxt_notification_permission,crate::automation::commands::open_xxt_automation_settings,crate::automation::commands::set_xxt_launch_at_login,
        commands::load_workspace,commands::list_workspaces,commands::switch_workspace,commands::load_global_workspace_root,commands::set_global_workspace_root,commands::choose_workspace_root,commands::reload_workspace,commands::commit,commands::resolve_conflict,commands::preview_import,commands::apply_import,commands::capture_school,commands::open_school_import,commands::navigate_school_import,commands::close_school_import,commands::export_backup,commands::preview_backup,commands::restore_backup])
    .build(context).expect("Unable to start local application; existing data has not been replaced")
    // 应用从暂停中恢复时，异步刷新自动化状态。
    .run(|app,event|{if matches!(event,tauri::RunEvent::Resumed){let app=app.clone();tauri::async_runtime::spawn(async move{let _=crate::automation::refresh(&app).await;});}});
}
