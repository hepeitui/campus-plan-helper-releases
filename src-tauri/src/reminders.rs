// SPDX-License-Identifier: AGPL-3.0-or-later
// 跨平台提醒运行时：协调数据库候选、系统调度、回调认领和通知提交。
// 平台能力经 trait 注入；提交前复核工作区与作业状态，不将系统提交等同于横幅展示。
use crate::{local_store::reminders::XxtAutomationSettings,workspace_runtime::WorkspaceRuntime};
use chrono::{DateTime,Utc};
use std::{future::Future,pin::Pin,sync::Arc};
pub type PlatformFuture<'a,T> = Pin<Box<dyn Future<Output=Result<T,String>>+Send+'a>>;
#[derive(Clone,Debug)]
pub struct ReminderNotification {pub workspace_id:String,pub job_id:String,pub title:String,pub body:String,pub kind:String,pub anchor_at:String}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum NotificationDelivery {Submitted,Blocked}
pub trait ReminderPlatform:Send+Sync {
    // 请求系统投递提醒，返回提交或拦截结果，不声称通知已展示。
    fn submit(&self,notification:ReminderNotification)->PlatformFuture<'_,NotificationDelivery>;
    /// 替换该工作区上次安排的唤醒；若 next 为 None，则取消原有安排。
    fn schedule<'a>(&'a self,workspace_id:&'a str,next:Option<DateTime<Utc>>,exact:bool)->PlatformFuture<'a,()>;
}
pub struct ReminderRuntime {workspace:Arc<WorkspaceRuntime>,platform:Arc<dyn ReminderPlatform>}
impl ReminderRuntime {
    // 绑定工作区运行时与平台提醒接口，让作业逻辑不依赖具体操作系统。
    pub fn new(workspace:Arc<WorkspaceRuntime>,platform:Arc<dyn ReminderPlatform>)->Self {Self{workspace,platform}}
    // 确认工作区仍是当前目标后，读取其自动化与提醒设置。
    pub async fn load(&self,workspace_id:&str)->Result<XxtAutomationSettings,String> {self.workspace.expected(workspace_id).await?.load_xxt_automation_settings().await.map_err(|e|e.to_string())}
    // 重算工作区提醒作业，按通知设置更新最近的系统唤醒时间或取消唤醒。
    pub async fn reconcile(&self,workspace_id:&str,now:DateTime<Utc>)->Result<(),String> {
        let _operation=self.workspace.operation.lock().await;
        let store=self.workspace.expected(workspace_id).await?;
        let jobs=store.reconcile_reminders(now).await.map_err(|e|e.to_string())?;
        let settings=store.load_xxt_automation_settings().await.map_err(|e|e.to_string())?;
        let next=if settings.system_notifications_enabled {jobs.iter().filter(|j|matches!(j.state.as_str(),"pending"|"failed"|"posting")).filter_map(|j|DateTime::parse_from_rfc3339(&j.fire_at).ok().map(|d|d.with_timezone(&Utc))).min().map(|d|d.max(now))}else{None};
        if let Err(error)=self.platform.schedule(workspace_id,next,settings.exact_reminders_enabled).await {store.record_reminder_schedule_error(&error).await.map_err(|e|e.to_string())?;return Err(error)}
        Ok(())
    }
    // 认领单个到期作业，按通知设置尝试提交，再记录提交、拦截或失败。
    pub async fn fire(&self,workspace_id:&str,job_id:&str,now:DateTime<Utc>)->Result<(),String> {
        let _operation=self.workspace.operation.lock().await;
        let store=self.workspace.expected(workspace_id).await?;
        let Some(claim)=store.claim_reminder(job_id,now).await.map_err(|e|e.to_string())? else {return Ok(())};
        let result=if claim.system_enabled {self.platform.submit(ReminderNotification{workspace_id:workspace_id.into(),job_id:claim.job.id.clone(),title:claim.title,body:claim.body,kind:claim.kind,anchor_at:claim.job.anchor_at}).await}else{Ok(NotificationDelivery::Blocked)};
        let (state,error)=match &result {Ok(NotificationDelivery::Submitted)=>("submitted",None),Ok(NotificationDelivery::Blocked)=>("blocked",None),Err(error)=>("failed",Some(error.as_str()))};
        store.finish_reminder(job_id,state,error).await.map_err(|e|e.to_string())?;
        result.map(|_|())
    }
    // 重算并处理工作区所有到期提醒，随后更新下一次唤醒并返回首个错误。
    pub async fn fire_due(&self,workspace_id:&str,now:DateTime<Utc>)->Result<(),String> {
        // 即使离线，也要在处理回调前先保存跳过已错过提醒档位的结果。
        let jobs={let _operation=self.workspace.operation.lock().await;self.workspace.expected(workspace_id).await?.reconcile_reminders(now).await.map_err(|e|e.to_string())?};
        let mut first_error=None;
        for job in jobs {if matches!(job.state.as_str(),"pending"|"failed"|"posting") && DateTime::parse_from_rfc3339(&job.fire_at).is_ok_and(|d|d.with_timezone(&Utc)<=now) {if let Err(error)=self.fire(workspace_id,&job.id,now).await {first_error.get_or_insert(error);}}}
        if let Err(error)=self.reconcile(workspace_id,now).await {first_error.get_or_insert(error);}
        first_error.map_or(Ok(()),Err)
    }
    // 撤销指定工作区的平台唤醒安排，不删除数据库中的提醒作业。
    pub async fn cancel_workspace(&self,workspace_id:&str)->Result<(),String> {self.platform.schedule(workspace_id,None,false).await}
}
