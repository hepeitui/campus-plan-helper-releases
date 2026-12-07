// Android 后台 JNI 入口：以应用上下文初始化存储、提醒、小组件和后台调度适配。
// 通过共享原生核心处理系统回调，不依赖 Activity，也不启动 Tauri 界面。
//! Application-context JNI entry points; no Activity or Tauri initialization.
use std::{sync::{Arc,OnceLock},path::PathBuf,pin::Pin,future::Future};
use jni::{JNIEnv,JavaVM,objects::{JObject,JString,GlobalRef,JValue},sys::jstring};
use crate::reminders::{ReminderPlatform,ReminderNotification,NotificationDelivery};
struct AndroidContext { vm:JavaVM, context:GlobalRef, scheduler:GlobalRef, background:GlobalRef, widgets:GlobalRef, root:PathBuf }
static CONTEXT:OnceLock<AndroidContext>=OnceLock::new();
static CORE:OnceLock<Arc<crate::background_runtime::BackgroundCore>>=OnceLock::new();
fn initialize(env:&mut JNIEnv<'_>,context:&JObject<'_>)->Result<(),String>{
    crate::native_storage::android::init(env,context).map_err(|e|e.to_string())?;
    if CONTEXT.get().is_none(){
        let app=env.call_method(context,"getApplicationContext","()Landroid/content/Context;",&[]).and_then(|v|v.l()).map_err(|_|"Android context unavailable")?;
        let storage=env.new_object("org/personal/campusplanner/NativeStorage","(Landroid/content/Context;)V",&[JValue::Object(&app)]).map_err(|_|"Android storage unavailable")?;
        let file=env.call_method(storage,"privateRoot","()Ljava/io/File;",&[]).and_then(|v|v.l()).map_err(|_|"Android storage unavailable")?;
        let path=env.call_method(file,"getAbsolutePath","()Ljava/lang/String;",&[]).and_then(|v|v.l()).map_err(|_|"Android storage unavailable")?;
        let root:String=env.get_string(&JString::from(path)).map_err(|_|"Android storage unavailable")?.into();
        let scheduler=env.find_class("org/personal/campusplanner/XxtReminderScheduler").map_err(|_|"Android scheduler unavailable")?;
        let background=env.find_class("org/personal/campusplanner/XxtBackgroundScheduler").map_err(|_|"Android worker unavailable")?;
        let widgets=env.find_class("org/personal/campusplanner/PlannerWidgetScheduler").map_err(|_|"Android widget scheduler unavailable")?;
        let data=AndroidContext{vm:env.get_java_vm().map_err(|_|"Android VM unavailable")?,context:env.new_global_ref(app).map_err(|_|"Android context unavailable")?,scheduler:env.new_global_ref(scheduler).map_err(|_|"Android scheduler unavailable")?,background:env.new_global_ref(background).map_err(|_|"Android worker unavailable")?,widgets:env.new_global_ref(widgets).map_err(|_|"Android widget scheduler unavailable")?,root:root.into()};
        let _=CONTEXT.set(data);
    }
    crate::background_runtime::install_reminder_platform(platform())?;
    Ok(())
}
async fn core()->Result<Arc<crate::background_runtime::BackgroundCore>,String>{
    if let Some(core)=CORE.get(){return Ok(core.clone())}
    let ctx=CONTEXT.get().ok_or("Android context unavailable")?;
    let core=crate::background_runtime::get_or_open(ctx.root.clone(),crate::native_storage::android::storage().map_err(|e|e.to_string())?,false).await?;
    let _=CORE.set(core.clone()); Ok(core)
}
fn java<T>(f:impl FnOnce(&mut JNIEnv<'_>,&AndroidContext)->jni::errors::Result<T>)->Result<T,String>{
    let ctx=CONTEXT.get().ok_or("Android context unavailable")?;
    let mut env=ctx.vm.attach_current_thread().map_err(|_|"Android VM unavailable")?;
    let result=f(&mut env,ctx); if result.is_err(){let _=env.exception_clear();}
    result.map_err(|_|"Android platform operation failed".into())
}
struct AndroidPlatform;
pub fn platform()->Arc<dyn ReminderPlatform>{Arc::new(AndroidPlatform)}
impl ReminderPlatform for AndroidPlatform {
    fn submit(&self,n:ReminderNotification)->Pin<Box<dyn Future<Output=Result<NotificationDelivery,String>>+Send+'_>>{Box::pin(async move{
        let accepted=java(|env,ctx|{let id=JObject::from(env.new_string(format!("{}:{}",n.workspace_id,n.job_id))?);let title=JObject::from(env.new_string(n.title)?);let body=JObject::from(env.new_string(n.body)?);
            env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"notify","(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&id),JValue::Object(&title),JValue::Object(&body)])?.z()})?;
        Ok(if accepted{NotificationDelivery::Submitted}else{NotificationDelivery::Blocked})
    })}
    fn schedule<'a>(&'a self,workspace:&'a str,at:Option<chrono::DateTime<chrono::Utc>>,exact:bool)->Pin<Box<dyn Future<Output=Result<(),String>>+Send+'a>>{
        let workspace=workspace.to_owned(); Box::pin(async move{java(|env,ctx|{let id=JObject::from(env.new_string(workspace)?);env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"schedule","(Landroid/content/Context;Ljava/lang/String;JZ)V",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&id),JValue::Long(at.map(|a|a.timestamp_millis()).unwrap_or(0)),JValue::Bool(exact.into())])?;Ok(())})})
    }
}
pub fn automation_permissions()->Result<(String,String,String),String>{let value=java(|env,ctx|{let value=env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"permissions","(Landroid/content/Context;)Ljava/lang/String;",&[JValue::Object(ctx.context.as_obj())])?.l()?;let text:String=env.get_string(&JString::from(value))?.into();Ok(text)})?;let v:Vec<String>=serde_json::from_str(&value).map_err(|_|"Android permission response invalid")?;if v.len()!=3{return Err("Android permission response invalid".into())}Ok((v[0].clone(),v[1].clone(),v[2].clone()))}
pub fn schedule_background(workspace:&str,grant:&str,minutes:u64)->Result<(),String>{java(|env,ctx|{let w=JObject::from(env.new_string(workspace)?);let g=JObject::from(env.new_string(grant)?);env.call_static_method(<&jni::objects::JClass>::from(ctx.background.as_obj()),"schedule","(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;J)V",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&w),JValue::Object(&g),JValue::Long(minutes as i64)])?;Ok(())})}
#[cfg(feature="desktop")]
pub fn request_notification_permission(app:&tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().xxt_native("requestXxtNotifications",serde_json::json!({})).map(|_|())}
#[cfg(feature="desktop")]
pub fn open_settings(app:&tauri::AppHandle,target:&str)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().xxt_native("openXxtSettings",serde_json::json!({"target":target})).map(|_|())}
pub fn cancel_background()->Result<(),String>{if let Some(core)=CORE.get(){core.xxt.cancel();}java(|env,ctx|{env.call_static_method(<&jni::objects::JClass>::from(ctx.background.as_obj()),"cancel","(Landroid/content/Context;)V",&[JValue::Object(ctx.context.as_obj())])?;Ok(())})}
/// Enqueues offline work only; safe while the workspace operation lock is held.
pub fn refresh_widgets()->Result<(),String>{java(|env,ctx|{env.call_static_method(<&jni::objects::JClass>::from(ctx.widgets.as_obj()),"refresh","(Landroid/content/Context;)V",&[JValue::Object(ctx.context.as_obj())])?;Ok(())})}
fn text(env:&mut JNIEnv<'_>,s:JString<'_>)->Result<String,String>{env.get_string(&s).map(Into::into).map_err(|_|"Invalid Android request".into())}
fn response(env:&mut JNIEnv<'_>,result:Result<serde_json::Value,String>)->jstring{let value=result.unwrap_or_else(|e|serde_json::json!({"error":e}));let _=env.exception_clear();env.new_string(value.to_string()).map(|s|s.into_raw()).unwrap_or(std::ptr::null_mut())}
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeRunBatch(mut env:JNIEnv,_this:JObject,context:JObject,workspace:JString,grant:JString,run:JString)->jstring{
    let result=(||{initialize(&mut env,&context)?;let w=text(&mut env,workspace)?;let g=text(&mut env,grant)?;let r=text(&mut env,run)?;crate::background_runtime::runtime().block_on(async{let c=core().await?;let result=c.xxt.run_background(&w,&g,&r,std::time::Duration::from_secs(240)).await?;serde_json::to_value(result).map_err(|_|"Background result unavailable".into())})})();response(&mut env,result)
}
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeReconcile(mut env:JNIEnv,_this:JObject,context:JObject)->jstring{
    let result=(||{initialize(&mut env,&context)?;crate::background_runtime::runtime().block_on(async{
        let c=core().await?;let w=c.workspace.current().await?.workspace_id;
        c.reminders.reconcile(&w,chrono::Utc::now()).await?;
        let enabled=c.workspace.active.read().await.load_xxt_automation_settings().await.map_err(|e|e.to_string())?.background_enabled;
        if enabled {
            if let Some(g)=c.xxt.background_grant().await? { schedule_background(&g.workspace_id,&g.grant_id,g.interval_minutes)?; }
            else { cancel_background()?; }
        } else { cancel_background()?; }
        Ok(serde_json::json!({"status":"complete"}))
    })})();response(&mut env,result)
}
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeFire(mut env:JNIEnv,_this:JObject,context:JObject,workspace:JString,job:JString)->jstring{
    let result=(||{initialize(&mut env,&context)?;let w=text(&mut env,workspace)?;let j=text(&mut env,job)?;crate::background_runtime::runtime().block_on(async{let c=core().await?;if j.is_empty(){c.reminders.fire_due(&w,chrono::Utc::now()).await?;}else{c.reminders.fire(&w,&j,chrono::Utc::now()).await?;}Ok(serde_json::json!({"status":"complete"}))})})();response(&mut env,result)
}
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeCancel(mut env:JNIEnv,_this:JObject,workspace:JString,grant:JString){let _=(text(&mut env,workspace),text(&mut env,grant));if let Some(c)=CORE.get(){c.xxt.cancel();}}
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeInitialize(mut env:JNIEnv,_this:JObject,context:JObject)->jstring {
    let result=initialize(&mut env,&context).and_then(|_|refresh_widgets()).map(|_|serde_json::json!({"status":"complete"}));
    response(&mut env,result)
}

#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_PlannerWidgetBridge_nativeSnapshot(mut env:JNIEnv,_this:JObject,context:JObject)->jstring {
    let result=(||{initialize(&mut env,&context)?;crate::background_runtime::runtime().block_on(async{
        let c=core().await?;
        let _operation=c.workspace.operation.lock().await;
        let workspace=c.workspace.current().await?;
        serde_json::to_value(crate::widgets::snapshot(&workspace,chrono::Utc::now())).map_err(|_|"Widget snapshot unavailable".into())
    })})();
    response(&mut env,result)
}
