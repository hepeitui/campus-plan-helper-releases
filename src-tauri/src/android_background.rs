// Android 后台 JNI 入口：以应用上下文初始化存储、提醒、小组件和后台调度适配。
// 通过共享原生核心处理系统回调，不依赖 Activity，也不启动 Tauri 界面。
//! 基于应用上下文的 JNI 入口，不初始化 Activity 或 Tauri。
use std::{sync::{Arc,OnceLock},path::PathBuf,pin::Pin,future::Future};
use jni::{JNIEnv,JavaVM,objects::{JObject,JString,GlobalRef,JValue},sys::jstring};
use crate::reminders::{ReminderPlatform,ReminderNotification,NotificationDelivery};
struct AndroidContext { vm:JavaVM, context:GlobalRef, scheduler:GlobalRef, background:GlobalRef, widgets:GlobalRef, root:PathBuf }
static CONTEXT:OnceLock<AndroidContext>=OnceLock::new();
static CORE:OnceLock<Arc<crate::background_runtime::BackgroundCore>>=OnceLock::new();
// 从应用上下文初始化私有存储和调度器，供不启动界面的系统回调复用。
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
// 复用或打开 Android 的共享后台核心，系统回调不创建缺失的存储。
async fn core()->Result<Arc<crate::background_runtime::BackgroundCore>,String>{
    if let Some(core)=CORE.get(){return Ok(core.clone())}
    let ctx=CONTEXT.get().ok_or("Android context unavailable")?;
    let core=crate::background_runtime::get_or_open(ctx.root.clone(),crate::native_storage::android::storage().map_err(|e|e.to_string())?,false).await?;
    let _=CORE.set(core.clone()); Ok(core)
}
// 将当前线程附加到 Java 虚拟机以调用 Android 接口，并在调用失败时清理 JNI 异常。
fn java<T>(f:impl FnOnce(&mut JNIEnv<'_>,&AndroidContext)->jni::errors::Result<T>)->Result<T,String>{
    let ctx=CONTEXT.get().ok_or("Android context unavailable")?;
    let mut env=ctx.vm.attach_current_thread().map_err(|_|"Android VM unavailable")?;
    let result=f(&mut env,ctx); if result.is_err(){let _=env.exception_clear();}
    result.map_err(|_|"Android platform operation failed".into())
}
struct AndroidPlatform;
// 创建 Android 提醒适配器，供共享后台核心提交通知和设定唤醒。
pub fn platform()->Arc<dyn ReminderPlatform>{Arc::new(AndroidPlatform)}
impl ReminderPlatform for AndroidPlatform {
    // 以工作区和作业的组合标识提交通知，并区分系统接受与拦截。
    fn submit(&self,n:ReminderNotification)->Pin<Box<dyn Future<Output=Result<NotificationDelivery,String>>+Send+'_>>{Box::pin(async move{
        let accepted=java(|env,ctx|{let id=JObject::from(env.new_string(format!("{}:{}",n.workspace_id,n.job_id))?);let title=JObject::from(env.new_string(n.title)?);let body=JObject::from(env.new_string(n.body)?);
            env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"notify","(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&id),JValue::Object(&title),JValue::Object(&body)])?.z()})?;
        Ok(if accepted{NotificationDelivery::Submitted}else{NotificationDelivery::Blocked})
    })}
    // 将工作区唤醒时间转成毫秒传给 Android 调度器；缺省时取消唤醒。
    fn schedule<'a>(&'a self,workspace:&'a str,at:Option<chrono::DateTime<chrono::Utc>>,exact:bool)->Pin<Box<dyn Future<Output=Result<(),String>>+Send+'a>>{
        let workspace=workspace.to_owned(); Box::pin(async move{java(|env,ctx|{let id=JObject::from(env.new_string(workspace)?);env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"schedule","(Landroid/content/Context;Ljava/lang/String;JZ)V",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&id),JValue::Long(at.map(|a|a.timestamp_millis()).unwrap_or(0)),JValue::Bool(exact.into())])?;Ok(())})})
    }
}
// 查询并解析通知权限、精确闹钟权限和后台运行限制三项系统状态。
pub fn automation_permissions()->Result<(String,String,String),String>{let value=java(|env,ctx|{let value=env.call_static_method(<&jni::objects::JClass>::from(ctx.scheduler.as_obj()),"permissions","(Landroid/content/Context;)Ljava/lang/String;",&[JValue::Object(ctx.context.as_obj())])?.l()?;let text:String=env.get_string(&JString::from(value))?.into();Ok(text)})?;let v:Vec<String>=serde_json::from_str(&value).map_err(|_|"Android permission response invalid")?;if v.len()!=3{return Err("Android permission response invalid".into())}Ok((v[0].clone(),v[1].clone(),v[2].clone()))}
// 将已授权工作区、授权标识和周期交给 Android 后台任务调度器。
pub fn schedule_background(workspace:&str,grant:&str,minutes:u64)->Result<(),String>{java(|env,ctx|{let w=JObject::from(env.new_string(workspace)?);let g=JObject::from(env.new_string(grant)?);env.call_static_method(<&jni::objects::JClass>::from(ctx.background.as_obj()),"schedule","(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;J)V",&[JValue::Object(ctx.context.as_obj()),JValue::Object(&w),JValue::Object(&g),JValue::Long(minutes as i64)])?;Ok(())})}
// 经界面插件发起 Android 通知权限申请，不把调用成功当成授权通过。
#[cfg(feature="desktop")]
pub fn request_notification_permission(app:&tauri::AppHandle)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().xxt_native("requestXxtNotifications",serde_json::json!({})).map(|_|())}
// 让 Android 界面插件打开指定的自动化系统设置页。
#[cfg(feature="desktop")]
pub fn open_settings(app:&tauri::AppHandle,target:&str)->Result<(),String>{use tauri_plugin_local_platform::LocalPlatformExt;app.local_platform().xxt_native("openXxtSettings",serde_json::json!({"target":target})).map(|_|())}
// 取消已打开核心中的学习通读取，并撤销 Android 的后台作业。
pub fn cancel_background()->Result<(),String>{if let Some(core)=CORE.get(){core.xxt.cancel();}java(|env,ctx|{env.call_static_method(<&jni::objects::JClass>::from(ctx.background.as_obj()),"cancel","(Landroid/content/Context;)V",&[JValue::Object(ctx.context.as_obj())])?;Ok(())})}
// 请 Android 小组件调度器安排一次刷新。
/// 只将离线工作加入队列；持有工作区操作锁时也可安全调用。
pub fn refresh_widgets()->Result<(),String>{java(|env,ctx|{env.call_static_method(<&jni::objects::JClass>::from(ctx.widgets.as_obj()),"refresh","(Landroid/content/Context;)V",&[JValue::Object(ctx.context.as_obj())])?;Ok(())})}
// 读取 JNI 参数里的 Java 字符串，并统一转换非法参数错误。
fn text(env:&mut JNIEnv<'_>,s:JString<'_>)->Result<String,String>{env.get_string(&s).map(Into::into).map_err(|_|"Invalid Android request".into())}
// 清理待处理的 JNI 异常，将执行结果或错误编码为 Java 侧可读取的 JSON。
fn response(env:&mut JNIEnv<'_>,result:Result<serde_json::Value,String>)->jstring{let value=result.unwrap_or_else(|e|serde_json::json!({"error":e}));let _=env.exception_clear();env.new_string(value.to_string()).map(|s|s.into_raw()).unwrap_or(std::ptr::null_mut())}
// 响应 Android 后台读取作业，将工作区、授权和运行标识交给同步服务限时处理。
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeRunBatch(mut env:JNIEnv,_this:JObject,context:JObject,workspace:JString,grant:JString,run:JString)->jstring{
    let result=(||{initialize(&mut env,&context)?;let w=text(&mut env,workspace)?;let g=text(&mut env,grant)?;let r=text(&mut env,run)?;crate::background_runtime::runtime().block_on(async{let c=core().await?;let result=c.xxt.run_background(&w,&g,&r,std::time::Duration::from_secs(240)).await?;serde_json::to_value(result).map_err(|_|"Background result unavailable".into())})})();response(&mut env,result)
}
// 按当前工作区重算提醒，并依据后台设置和现有授权恢复或撤销周期读取。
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
// 响应 Android 的提醒唤醒；作业标识为空时处理该工作区的所有到期提醒。
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeFire(mut env:JNIEnv,_this:JObject,context:JObject,workspace:JString,job:JString)->jstring{
    let result=(||{initialize(&mut env,&context)?;let w=text(&mut env,workspace)?;let j=text(&mut env,job)?;crate::background_runtime::runtime().block_on(async{let c=core().await?;if j.is_empty(){c.reminders.fire_due(&w,chrono::Utc::now()).await?;}else{c.reminders.fire(&w,&j,chrono::Utc::now()).await?;}Ok(serde_json::json!({"status":"complete"}))})})();response(&mut env,result)
}
// 响应 Android 的取消信号，仅在后台核心已经打开时中止学习通读取。
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeCancel(mut env:JNIEnv,_this:JObject,workspace:JString,grant:JString){let _=(text(&mut env,workspace),text(&mut env,grant));if let Some(c)=CORE.get(){c.xxt.cancel();}}
// 在 Android 原生初始化回调中准备共享适配器，并安排小组件刷新。
#[no_mangle]
pub extern "system" fn Java_org_personal_campusplanner_XxtNativeBridge_nativeInitialize(mut env:JNIEnv,_this:JObject,context:JObject)->jstring {
    let result=initialize(&mut env,&context).and_then(|_|refresh_widgets()).map(|_|serde_json::json!({"status":"complete"}));
    response(&mut env,result)
}

// 读取当前工作区并返回小组件所需的展示快照，不向 Android 传递完整记录。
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
