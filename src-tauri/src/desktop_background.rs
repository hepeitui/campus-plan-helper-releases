// SPDX-License-Identifier: AGPL-3.0-or-later
// 桌面后台适配：维护提醒唤醒期限、系统通知发送与主窗口显示入口。
// 通过共享通知器唤醒原生调度，并将托盘与窗口交互接入现有应用生命周期。
use crate::reminders::{NotificationDelivery, PlatformFuture, ReminderNotification, ReminderPlatform};
use chrono::{DateTime,Utc};
use std::{collections::HashMap,sync::{Arc,OnceLock,Mutex}};
use tauri::{Manager,menu::{Menu,MenuItem},tray::{TrayIconBuilder,TrayIconEvent}};
use tauri_plugin_notification::NotificationExt;

static APP:OnceLock<tauri::AppHandle>=OnceLock::new();
static WAKE:OnceLock<tokio::sync::Notify>=OnceLock::new();
static DEADLINES:OnceLock<Mutex<HashMap<String,DateTime<Utc>>>>=OnceLock::new();
pub fn reminder_wake()->&'static tokio::sync::Notify{WAKE.get_or_init(tokio::sync::Notify::new)}
pub fn next_reminder()->Option<DateTime<Utc>>{DEADLINES.get_or_init(||Mutex::new(HashMap::new())).lock().unwrap_or_else(|e|e.into_inner()).values().copied().min()}
pub struct DesktopReminderPlatform;
impl ReminderPlatform for DesktopReminderPlatform {
    fn submit(&self,notification:ReminderNotification)->PlatformFuture<'_,NotificationDelivery>{Box::pin(async move {
        let app=APP.get().ok_or("DESKTOP_NOTIFICATIONS_NOT_INITIALIZED")?;
        app.notification().builder().title(notification.title).body(notification.body).show().map_err(|e|e.to_string())?;
        // The plugin submits asynchronously. This is not evidence that Windows displayed a banner.
        Ok(NotificationDelivery::Submitted)
    })}
    fn schedule<'a>(&'a self,workspace_id:&'a str,next:Option<DateTime<Utc>>,_exact:bool)->PlatformFuture<'a,()>{
        Box::pin(async move {
            let mut deadlines=DEADLINES.get_or_init(||Mutex::new(HashMap::new())).lock().map_err(|_|"REMINDER_TIMER_POISONED")?;
            let previous=deadlines.get(workspace_id).copied();
            if let Some(next)=next{deadlines.insert(workspace_id.to_owned(),next);}else{deadlines.remove(workspace_id);}
            if previous!=next{reminder_wake().notify_one();}
            Ok(())
        })
    }
}
pub fn platform()->Arc<dyn ReminderPlatform>{Arc::new(DesktopReminderPlatform)}
pub fn show(app:&tauri::AppHandle){if let Some(window)=app.get_webview_window("main"){let _=window.unminimize();let _=window.show();let _=window.set_focus();}}
pub fn install(app:&tauri::AppHandle)->Result<(),String>{
    let _=APP.set(app.clone());
    let open=MenuItem::with_id(app,"xxt-open","打开学程",true,None::<&str>).map_err(|e|e.to_string())?;
    let read=MenuItem::with_id(app,"xxt-read","立即读取学习通",true,None::<&str>).map_err(|e|e.to_string())?;
    let pause=MenuItem::with_id(app,"xxt-pause","暂停／继续后台运行",true,None::<&str>).map_err(|e|e.to_string())?;
    let quit=MenuItem::with_id(app,"xxt-quit","退出并停止后台",true,None::<&str>).map_err(|e|e.to_string())?;
    let menu=Menu::with_items(app,&[&open,&read,&pause,&quit]).map_err(|e|e.to_string())?;
    let mut tray=TrayIconBuilder::with_id("planner-background").tooltip("学程").menu(&menu).show_menu_on_left_click(true)
        .on_menu_event(|app,event|{
            match event.id.as_ref(){
                "xxt-open"=>show(app),
                "xxt-quit"=>{if let Some(automation)=app.try_state::<Arc<crate::automation::Automation>>(){automation.stop();}app.exit(0);},
                "xxt-read"=>{let app=app.clone();tauri::async_runtime::spawn(async move{if let Some(automation)=app.try_state::<Arc<crate::automation::Automation>>(){automation.read_now().await;}});},
                "xxt-pause"=>{let app=app.clone();tauri::async_runtime::spawn(async move{if let Some(automation)=app.try_state::<Arc<crate::automation::Automation>>(){if let Err(error)=automation.toggle_background().await{automation.record_error(error);show(&app);}}});},
                _=>{}
            }
        }).on_tray_icon_event(|tray,event|{if matches!(event,TrayIconEvent::DoubleClick{..}){show(tray.app_handle());}});
    if let Some(icon)=app.default_window_icon(){tray=tray.icon(icon.clone());}
    tray.build(app).map_err(|e|e.to_string())?;
    Ok(())
}
