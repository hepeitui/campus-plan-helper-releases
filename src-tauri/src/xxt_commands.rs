// 学习通界面命令适配：将登录、只读预览、确认保存和断开操作接入原生共享状态。
// 为前台读取关联进度事件，业务与凭据管理委托无界面核心，不向界面返回认证秘密。
//! 无界面的学习通核心与用户界面之间的适配层。
use crate::{runtime::AppState,xxt_sync::{XxtSync,XxtStatus,XxtPreview,XxtUpdate}};
use std::sync::Arc;
use tauri::{Emitter,State};
type Result<T> = std::result::Result<T,String>;
// 向界面返回当前工作区的学习通连接和同步状态。
#[tauri::command]
pub async fn xxt_sync_status(service:State<'_,Arc<XxtSync>>)->Result<XxtStatus>{service.status().await}
// 在当前工作区验证并连接学习通，按用户选择记住登录，再刷新排程。
#[tauri::command]
pub async fn connect_xxt_sync(app:tauri::AppHandle,state:State<'_,Arc<AppState>>,service:State<'_,Arc<XxtSync>>,account:String,password:String,remember:bool)->Result<XxtStatus>{
 let mut account=zeroize::Zeroizing::new(account);
 let mut password=zeroize::Zeroizing::new(password);
 let workspace=state.current().await?.workspace_id;let epoch=state.xxt_epoch();
 let mut status=service.connect_password(std::mem::take(&mut *account),std::mem::take(&mut *password),workspace,epoch,remember).await?;
 if let Err(error)=crate::automation::refresh(&app).await{status=service.scheduling_failed(&error).await;}
 Ok(status)
}
// 响应界面的取消操作，通知学习通服务停止进行中的登录。
#[tauri::command]
pub fn cancel_xxt_login(service:State<'_,Arc<XxtSync>>){service.cancel();}
// 读取所选分类以生成未保存的预览，并通过界面通道转发本次读取的进度。
#[tauri::command]
pub async fn preview_xxt_sync(service:State<'_,Arc<XxtSync>>,categories:Vec<String>,with_default_reminders:bool,operation_id:String,on_progress:tauri::ipc::Channel<crate::xxt_progress::XxtReadProgress>)->Result<XxtPreview>{let observer=crate::xxt_progress::ReadObserver::new(operation_id,move |progress|{let _=on_progress.send(progress);});service.preview(categories,with_default_reminders,Some(observer)).await}
// 保存用户确认的冻结预览，刷新排程并广播工作区更新。
#[tauri::command]
pub async fn apply_xxt_sync(app:tauri::AppHandle,service:State<'_,Arc<XxtSync>>,preview_id:String,enable_automatic:bool,interval_minutes:u64)->Result<XxtUpdate>{let mut update=service.apply(preview_id,enable_automatic,interval_minutes).await?;if let Err(error)=crate::automation::refresh(&app).await{update.status=service.scheduling_failed(&error).await;}let _=app.emit("xxt-sync-updated",&update);Ok(update)}
// 更新自动同步开关和间隔；关闭时先取消正在进行的读取，再刷新排程。
#[tauri::command]
pub async fn configure_xxt_sync(app:tauri::AppHandle,service:State<'_,Arc<XxtSync>>,enabled:bool,interval_minutes:u64)->Result<XxtStatus>{if !enabled{service.cancel();}let result=service.configure(enabled,interval_minutes).await;let refresh=crate::automation::refresh(&app).await;let mut status=result?;if let Err(error)=refresh{status=service.scheduling_failed(&error).await;}Ok(status)}
// 按已授权的范围立即同步，将进度发给发起方，保存后刷新排程并广播更新。
#[tauri::command]
pub async fn sync_xxt_now(app:tauri::AppHandle,service:State<'_,Arc<XxtSync>>,operation_id:String,on_progress:tauri::ipc::Channel<crate::xxt_progress::XxtReadProgress>)->Result<XxtUpdate>{let observer=crate::xxt_progress::ReadObserver::new(operation_id,move |progress|{let _=on_progress.send(progress);});let mut update=service.now(false,Some(observer)).await?;if let Err(error)=crate::automation::refresh(&app).await{update.status=service.scheduling_failed(&error).await;}let _=app.emit("xxt-sync-updated",&update);Ok(update)}
// 取消进行中的操作并断开连接，停止后台排程但保留已导入的数据。
#[tauri::command]
pub async fn disconnect_xxt_sync(app:tauri::AppHandle,service:State<'_,Arc<XxtSync>>)->Result<XxtStatus>{service.cancel();let result=service.disconnect().await;let refresh=crate::automation::refresh(&app).await;let mut status=result?;if let Err(error)=refresh{status.last_error=Some(format!("连接已断开，但停止后台排程失败：{error}"));}Ok(status)}
// 按操作 ID 请求取消仍可中断的前台读取，返回取消是否被接受。
#[tauri::command]
pub fn cancel_xxt_read(service:State<'_,Arc<XxtSync>>,operation_id:String)->bool{service.cancel_read(&operation_id)}
