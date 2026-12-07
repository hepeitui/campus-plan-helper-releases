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
    fn submit(&self,notification:ReminderNotification)->PlatformFuture<'_,NotificationDelivery>;
    /// Replaces the workspace's previous wake-up, or cancels it when next is None.
    fn schedule<'a>(&'a self,workspace_id:&'a str,next:Option<DateTime<Utc>>,exact:bool)->PlatformFuture<'a,()>;
}
pub struct ReminderRuntime {workspace:Arc<WorkspaceRuntime>,platform:Arc<dyn ReminderPlatform>}
impl ReminderRuntime {
    pub fn new(workspace:Arc<WorkspaceRuntime>,platform:Arc<dyn ReminderPlatform>)->Self {Self{workspace,platform}}
    pub async fn load(&self,workspace_id:&str)->Result<XxtAutomationSettings,String> {self.workspace.expected(workspace_id).await?.load_xxt_automation_settings().await.map_err(|e|e.to_string())}
    pub async fn reconcile(&self,workspace_id:&str,now:DateTime<Utc>)->Result<(),String> {
        let _operation=self.workspace.operation.lock().await;
        let store=self.workspace.expected(workspace_id).await?;
        let jobs=store.reconcile_reminders(now).await.map_err(|e|e.to_string())?;
        let settings=store.load_xxt_automation_settings().await.map_err(|e|e.to_string())?;
        let next=if settings.system_notifications_enabled {jobs.iter().filter(|j|matches!(j.state.as_str(),"pending"|"failed"|"posting")).filter_map(|j|DateTime::parse_from_rfc3339(&j.fire_at).ok().map(|d|d.with_timezone(&Utc))).min().map(|d|d.max(now))}else{None};
        if let Err(error)=self.platform.schedule(workspace_id,next,settings.exact_reminders_enabled).await {store.record_reminder_schedule_error(&error).await.map_err(|e|e.to_string())?;return Err(error)}
        Ok(())
    }
    pub async fn fire(&self,workspace_id:&str,job_id:&str,now:DateTime<Utc>)->Result<(),String> {
        let _operation=self.workspace.operation.lock().await;
        let store=self.workspace.expected(workspace_id).await?;
        let Some(claim)=store.claim_reminder(job_id,now).await.map_err(|e|e.to_string())? else {return Ok(())};
        let result=if claim.system_enabled {self.platform.submit(ReminderNotification{workspace_id:workspace_id.into(),job_id:claim.job.id.clone(),title:claim.title,body:claim.body,kind:claim.kind,anchor_at:claim.job.anchor_at}).await}else{Ok(NotificationDelivery::Blocked)};
        let (state,error)=match &result {Ok(NotificationDelivery::Submitted)=>("submitted",None),Ok(NotificationDelivery::Blocked)=>("blocked",None),Err(error)=>("failed",Some(error.as_str()))};
        store.finish_reminder(job_id,state,error).await.map_err(|e|e.to_string())?;
        result.map(|_|())
    }
    pub async fn fire_due(&self,workspace_id:&str,now:DateTime<Utc>)->Result<(),String> {
        // Persist threshold jumping before processing callbacks, even when offline.
        let jobs={let _operation=self.workspace.operation.lock().await;self.workspace.expected(workspace_id).await?.reconcile_reminders(now).await.map_err(|e|e.to_string())?};
        let mut first_error=None;
        for job in jobs {if matches!(job.state.as_str(),"pending"|"failed"|"posting") && DateTime::parse_from_rfc3339(&job.fire_at).is_ok_and(|d|d.with_timezone(&Utc)<=now) {if let Err(error)=self.fire(workspace_id,&job.id,now).await {first_error.get_or_insert(error);}}}
        if let Err(error)=self.reconcile(workspace_id,now).await {first_error.get_or_insert(error);}
        first_error.map_or(Ok(()),Err)
    }
    pub async fn cancel_workspace(&self,workspace_id:&str)->Result<(),String> {self.platform.schedule(workspace_id,None,false).await}
}
