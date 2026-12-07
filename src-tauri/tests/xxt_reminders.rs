// SPDX-License-Identifier: AGPL-3.0-or-later
// 提醒全链路回归：使用固定时间和临时数据库验证阈值计算、认领、系统投递与恢复。
// 覆盖来源完成、日程修改、删除和冲突取消旧回调，以及权限关闭时的持久化去重。
use campus_planner_lib::{local_store::{Identity,LocalStore},model::{Command,EntityKind,ImportDraft}};
use chrono::{DateTime,Utc};
use serde_json::json;
use uuid::Uuid;
fn now()->DateTime<Utc> {DateTime::parse_from_rfc3339("2026-12-01T09:00:00Z").unwrap().with_timezone(&Utc)}
fn identity()->Identity {Identity{device_id:Uuid::new_v4().to_string(),secure_binding:Uuid::new_v4().to_string()}}
async fn seed(store:&LocalStore,category:&str,start:Option<&str>,completed:bool) {
    let task=Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":"task","title":"Deadline","status":"todo","start":start,"due":"2026-12-01T12:00:00Z","sourceId":"binding","sourceStatus":json!({"sourceCompleted":completed,"sourceClosed":false}).to_string(),"reminders":[{"minutesBefore":4320},{"minutesBefore":1440},{"minutesBefore":240},{"minutesBefore":60}]}))};
    let binding=Command{id:"binding".into(),kind:EntityKind::SourceBinding,deleted:false,payload:Some(json!({"id":"binding","platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":"a".repeat(64),"entityId":"task","businessKey":format!("{category}:course:class:work"),"entityKind":"task"}))};
    let preview=store.preview_import(ImportDraft{workspace_id:store.workspace_id().into(),generation:"fixture".into(),fingerprint:"fixture".into(),commands:vec![task,binding]}).await.unwrap();
    store.apply_import(&preview.preview_id).await.unwrap();
}
#[tokio::test]
async fn missed_thresholds_claim_only_the_most_urgent_and_survive_restart() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let identity=identity();
    let store=LocalStore::open(root.path(),&id,identity.clone()).await.unwrap();seed(&store,"assignments",None,false).await;
    let jobs=store.reconcile_reminders(now()).await.unwrap();
    assert_eq!(jobs.iter().filter(|j|j.state=="skipped").count(),2);
    let due=jobs.iter().find(|j|j.minutes_before==240).unwrap();
    let claim=store.claim_reminder(&due.id,now()).await.unwrap().unwrap();assert!(!claim.system_enabled);
    assert_eq!(store.list_notification_events().await.unwrap().len(),1);
    assert!(store.claim_reminder(&due.id,now()).await.unwrap().is_none());
    store.finish_reminder(&due.id,"blocked",None).await.unwrap();let job_id=due.id.clone();
    store.close().await;
    let store=LocalStore::open(root.path(),&id,identity).await.unwrap();
    assert!(store.claim_reminder(&job_id,now()).await.unwrap().is_none());
    assert_eq!(store.reconcile_reminders(now()).await.unwrap().iter().find(|j|j.id==job_id).unwrap().state,"blocked");
}
#[tokio::test]
async fn exam_start_is_not_substituted_with_its_end_and_source_completion_suppresses_jobs() {
    for (category,start,completed,expected) in [("exams",None,false,0),("assignments",None,true,0),("exams",Some("2026-12-01T10:00:00Z"),false,4)] {
        let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
        seed(&store,category,start,completed).await;let jobs=store.reconcile_reminders(now()).await.unwrap();assert_eq!(jobs.len(),expected);
        if expected>0 {assert!(jobs.iter().all(|j|j.anchor_at=="2026-12-01T10:00:00+00:00"));}
    }
}
#[tokio::test]
async fn schema_two_migration_keeps_identity_business_state_and_defaults_permissions_off() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let identity=identity();
    let store=LocalStore::open(root.path(),&id,identity.clone()).await.unwrap();seed(&store,"assignments",None,false).await;
    let before=store.load_workspace(&id).await.unwrap();store.close().await;
    let db=root.path().join("workspaces").join(&id).join("planner.sqlite3");
    let options=sqlx::sqlite::SqliteConnectOptions::new().filename(db);
    let pool=sqlx::SqlitePool::connect_with(options).await.unwrap();
    sqlx::query("DROP TABLE reminder_jobs").execute(&pool).await.unwrap();sqlx::query("DROP TABLE xxt_automation_settings").execute(&pool).await.unwrap();sqlx::query("PRAGMA user_version=2").execute(&pool).await.unwrap();pool.close().await;
    let store=LocalStore::open(root.path(),&id,identity).await.unwrap();assert_eq!(store.load_workspace(&id).await.unwrap(),before);
    assert_eq!(store.load_xxt_automation_settings().await.unwrap(),Default::default());assert_eq!(store.reconcile_reminders(now()).await.unwrap().len(),4);
}

#[tokio::test]
async fn completing_task_cancels_unfired_jobs_and_expired_anchors_are_never_claimed() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
    seed(&store,"assignments",None,false).await;
    let jobs=store.reconcile_reminders(now()).await.unwrap();
    let workspace=store.load_workspace(&id).await.unwrap();
    let task=workspace.entities.iter().find(|e|e.id=="task").unwrap();
    let mut payload=task.versions[0].payload.clone().unwrap();payload["status"]=json!("done");
    store.commit(Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(payload)},task.revision).await.unwrap();
    let cancelled=store.reconcile_reminders(now()).await.unwrap();
    assert!(cancelled.iter().filter(|j|j.minutes_before<=240).all(|j|j.state=="cancelled"));
    for job in jobs {assert!(store.claim_reminder(&job.id,now()).await.unwrap().is_none());}
}

#[tokio::test]
async fn failed_platform_delivery_keeps_one_message_and_lease_recovers_after_crash() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
    seed(&store,"assignments",None,false).await;
    let jobs=store.reconcile_reminders(now()).await.unwrap();let job=jobs.iter().find(|j|j.minutes_before==240).unwrap();
    assert!(store.claim_reminder(&job.id,now()).await.unwrap().is_some());
    assert!(store.claim_reminder(&job.id,now()+chrono::Duration::seconds(44)).await.unwrap().is_none());
    assert!(store.claim_reminder(&job.id,now()+chrono::Duration::seconds(46)).await.unwrap().is_some());
    store.finish_reminder(&job.id,"failed",Some("platform unavailable")).await.unwrap();
    assert_eq!(store.list_notification_events().await.unwrap().len(),1);
    let jobs=store.reconcile_reminders(now()+chrono::Duration::hours(4)).await.unwrap();
    assert!(jobs.iter().all(|j|j.state=="skipped"));
    assert!(store.claim_reminder(&job.id,now()+chrono::Duration::hours(4)).await.unwrap().is_none());
}

fn schedule_payload()->serde_json::Value {json!({"title":"独立日程","start":"2026-12-01T14:00:00+08:00","end":"2026-12-01T15:30:00+08:00","reminders":[{"minutesBefore":10}]})}
fn schedule_command(payload:Option<serde_json::Value>)->Command {Command{id:"schedule".into(),kind:EntityKind::Schedule,deleted:payload.is_none(),payload}}
fn schedule_now()->DateTime<Utc> {DateTime::parse_from_rfc3339("2026-12-01T13:50:00+08:00").unwrap().with_timezone(&Utc)}

#[test]
fn automation_patch_is_partial_and_rejects_unknown_fields() {
    use campus_planner_lib::local_store::reminders::XxtAutomationPatch;
    let patch: XxtAutomationPatch=serde_json::from_value(json!({"systemNotificationsEnabled":false})).unwrap();
    assert_eq!(patch.system_notifications_enabled,Some(false));
    assert_eq!(patch.background_enabled,None);assert_eq!(patch.exact_reminders_enabled,None);
    assert!(serde_json::from_value::<XxtAutomationPatch>(json!({"unknown":true})).is_err());
}

#[tokio::test]
async fn schedule_start_survives_restart_and_end_edits_without_reposting() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let identity=identity();
    let store=LocalStore::open(root.path(),&id,identity.clone()).await.unwrap();
    store.commit(schedule_command(Some(schedule_payload())),0).await.unwrap();
    let jobs=store.reconcile_reminders(schedule_now()).await.unwrap();assert_eq!(jobs.len(),1);
    let job=&jobs[0];assert_eq!(job.anchor_at,"2026-12-01T06:00:00+00:00");assert_eq!(job.fire_at,"2026-12-01T05:50:00+00:00");
    let claim=store.claim_reminder(&job.id,schedule_now()).await.unwrap().unwrap();
    assert_eq!(claim.kind,"schedule_start");assert_eq!(claim.body,"日程即将开始：独立日程");assert!(!claim.system_enabled);
    let events=serde_json::to_value(store.list_notification_events().await.unwrap()).unwrap();
    assert!(events.to_string().contains(&format!("schedule-reminder:{}",job.id)));
    store.finish_reminder(&job.id,"submitted",None).await.unwrap();
    let mut payload=schedule_payload();payload["end"]=json!("2026-12-02T15:30:00+08:00");
    store.commit(schedule_command(Some(payload)),1).await.unwrap();let job_id=job.id.clone();store.close().await;
    let store=LocalStore::open(root.path(),&id,identity).await.unwrap();
    assert_eq!(store.reconcile_reminders(schedule_now()).await.unwrap()[0].state,"submitted");
    assert!(store.claim_reminder(&job_id,schedule_now()).await.unwrap().is_none());
    assert_eq!(store.list_notification_events().await.unwrap().len(),1);
}

#[tokio::test]
async fn schedule_changes_deletion_conflicts_and_sync_deletion_invalidate_old_callbacks() {
    use campus_planner_lib::sync::snapshot::SyncSnapshot;
    for change in ["start","rules","delete","conflict","sync-delete"] {
        let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
        let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
        let saved=store.commit(schedule_command(Some(schedule_payload())),0).await.unwrap();
        let job=store.reconcile_reminders(schedule_now()).await.unwrap().remove(0);
        match change {
            "delete"=>{store.commit(schedule_command(None),1).await.unwrap();}
            "start"|"rules"=>{
                let mut payload=schedule_payload();
                if change=="start" {payload["start"]=json!("2026-12-01T14:10:00+08:00")} else {payload["reminders"]=json!([])}
                store.commit(schedule_command(Some(payload)),1).await.unwrap();
            }
            _=>{
                let snapshot=if change=="sync-delete" {
                    let mut body=serde_json::to_value(SyncSnapshot::from_workspace(&saved).unwrap()).unwrap();
                    let device=&saved.device_id;let version=&mut body["entities"][0]["versions"][0];
                    version["clock"][device]=json!(2);version["versionId"]=json!(format!("{device}:2"));version["deleted"]=json!(true);version["payload"]=serde_json::Value::Null;
                    serde_json::from_value::<SyncSnapshot>(body).unwrap()
                } else {
                    let device=Uuid::new_v4().to_string();
                    serde_json::from_value::<SyncSnapshot>(json!({"format":3,"workspaceId":id,"entities":[{"id":"schedule","kind":"schedule","versions":[{"versionId":format!("{device}:1"),"clock":{(device.clone()):1},"deleted":false,"payload":schedule_payload()}]}]})).unwrap()
                };
                let merged=store.merge_snapshots(&[snapshot]).await.unwrap();
                if change=="conflict" {assert_eq!(merged.entities[0].versions.len(),2)} else {assert!(merged.entities[0].versions[0].deleted)}
            }
        }
        assert!(store.claim_reminder(&job.id,schedule_now()).await.unwrap().is_none(),"{change}");
        assert_eq!(store.reconcile_reminders(schedule_now()).await.unwrap().iter().find(|j|j.id==job.id).unwrap().state,"cancelled","{change}");
        assert!(store.list_notification_events().await.unwrap().is_empty());
    }
}

#[derive(Default)]
struct MemoryStorage(std::sync::Mutex<std::collections::HashMap<Uuid,Identity>>);
impl campus_planner_lib::native_storage::NativeStorage for MemoryStorage {
    fn identity(&self,_:&std::path::Path,id:Uuid,create:bool,_:bool)->Result<Identity,campus_planner_lib::native_storage::StorageError> {
        let mut identities=self.0.lock().unwrap();
        if let Some(value)=identities.get(&id) {return Ok(value.clone())}
        if !create {return Err(campus_planner_lib::native_storage::StorageError("IDENTITY_MISSING"))}
        let value=identity();identities.insert(id,value.clone());Ok(value)
    }
    fn load(&self,_:&std::path::Path,_:&str)->Result<Option<Vec<u8>>,campus_planner_lib::native_storage::StorageError> {Ok(None)}
    fn store(&self,_:&std::path::Path,_:&str,_:&[u8])->Result<(),campus_planner_lib::native_storage::StorageError> {Ok(())}
    fn remove(&self,_:&std::path::Path,_:&str)->Result<(),campus_planner_lib::native_storage::StorageError> {Ok(())}
}
#[derive(Default)]
struct RecordingPlatform {
    schedules:std::sync::Mutex<Vec<(String,Option<DateTime<Utc>>,bool)>>,
    submissions:std::sync::Mutex<Vec<campus_planner_lib::reminders::ReminderNotification>>,
    outcomes:std::sync::Mutex<std::collections::VecDeque<Result<campus_planner_lib::reminders::NotificationDelivery,String>>>,
}
impl campus_planner_lib::reminders::ReminderPlatform for RecordingPlatform {
    fn submit(&self,n:campus_planner_lib::reminders::ReminderNotification)->campus_planner_lib::reminders::PlatformFuture<'_,campus_planner_lib::reminders::NotificationDelivery> {
        self.submissions.lock().unwrap().push(n);
        let result=self.outcomes.lock().unwrap().pop_front().unwrap_or(Ok(campus_planner_lib::reminders::NotificationDelivery::Submitted));
        Box::pin(async move {result})
    }
    fn schedule<'a>(&'a self,id:&'a str,next:Option<DateTime<Utc>>,exact:bool)->campus_planner_lib::reminders::PlatformFuture<'a,()> {
        self.schedules.lock().unwrap().push((id.into(),next,exact));Box::pin(async {Ok(())})
    }
}

#[tokio::test]
async fn native_runtime_schedules_and_submits_without_source_or_background_authorization() {
    use campus_planner_lib::{reminders::ReminderRuntime,workspace_runtime::WorkspaceRuntime,local_store::reminders::XxtAutomationSettings};
    use std::sync::Arc;
    let root=tempfile::tempdir().unwrap();let workspace=WorkspaceRuntime::get_or_open(root.path().into(),Arc::new(MemoryStorage::default()),true).await.unwrap();
    let id=workspace.current().await.unwrap().workspace_id;let store=workspace.expected(&id).await.unwrap();
    store.commit(schedule_command(Some(schedule_payload())),0).await.unwrap();
    store.configure_xxt_automation(XxtAutomationSettings{background_enabled:false,system_notifications_enabled:true,exact_reminders_enabled:true}).await.unwrap();
    let platform=Arc::new(RecordingPlatform::default());let runtime=ReminderRuntime::new(workspace,platform.clone());
    runtime.reconcile(&id,schedule_now()-chrono::Duration::minutes(1)).await.unwrap();
    assert_eq!(platform.schedules.lock().unwrap().as_slice(),&[(id.clone(),Some(schedule_now()),true)]);
    runtime.fire_due(&id,schedule_now()).await.unwrap();runtime.fire_due(&id,schedule_now()).await.unwrap();
    let submitted=platform.submissions.lock().unwrap();assert_eq!(submitted.len(),1);
    assert_eq!(submitted[0].workspace_id,id);assert_eq!(submitted[0].title,"独立日程");assert_eq!(submitted[0].body,"日程即将开始：独立日程");
    assert_eq!(submitted[0].kind,"schedule_start");assert_eq!(submitted[0].anchor_at,"2026-12-01T06:00:00+00:00");
    assert_eq!(platform.schedules.lock().unwrap().last().unwrap(),&(id,None,true));
}

#[tokio::test]
async fn schedule_threshold_jumping_expiry_and_platform_failure_keep_persistent_dedup() {
    use campus_planner_lib::{reminders::{ReminderRuntime,NotificationDelivery},workspace_runtime::WorkspaceRuntime,local_store::reminders::XxtAutomationSettings};
    use std::sync::Arc;
    for blocked in [false,true] {
        let root=tempfile::tempdir().unwrap();let workspace=WorkspaceRuntime::get_or_open(root.path().into(),Arc::new(MemoryStorage::default()),true).await.unwrap();
        let id=workspace.current().await.unwrap().workspace_id;let store=workspace.expected(&id).await.unwrap();
        let mut payload=schedule_payload();payload["reminders"]=json!([{"minutesBefore":60},{"minutesBefore":10},{"minutesBefore":1}]);
        store.commit(schedule_command(Some(payload)),0).await.unwrap();
        store.configure_xxt_automation(XxtAutomationSettings{system_notifications_enabled:true,..Default::default()}).await.unwrap();
        let platform=Arc::new(RecordingPlatform::default());
        platform.outcomes.lock().unwrap().extend(if blocked {vec![Ok(NotificationDelivery::Blocked)]} else {vec![Err("offline".into()),Ok(NotificationDelivery::Submitted)]});
        let runtime=ReminderRuntime::new(workspace,platform.clone());
        assert_eq!(runtime.fire_due(&id,schedule_now()).await.is_err(),!blocked);
        let jobs=store.reconcile_reminders(schedule_now()).await.unwrap();
        assert_eq!(jobs.iter().find(|j|j.minutes_before==60).unwrap().state,"skipped");
        assert_eq!(jobs.iter().find(|j|j.minutes_before==10).unwrap().state,if blocked {"blocked"} else {"pending"});
        runtime.fire_due(&id,schedule_now()).await.unwrap();
        assert_eq!(store.list_notification_events().await.unwrap().len(),1);
        assert_eq!(platform.submissions.lock().unwrap().len(),if blocked {1} else {2});
        runtime.fire_due(&id,schedule_now()+chrono::Duration::minutes(10)).await.unwrap();
        assert_eq!(store.reconcile_reminders(schedule_now()+chrono::Duration::minutes(10)).await.unwrap().iter().find(|j|j.minutes_before==1).unwrap().state,"skipped");
    }
}

#[tokio::test]
async fn schedule_empty_rules_do_not_schedule_and_posting_lease_recovers_once() {
    let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
    let mut payload=schedule_payload();payload["reminders"]=json!([]);
    store.commit(schedule_command(Some(payload)),0).await.unwrap();
    assert!(store.reconcile_reminders(schedule_now()).await.unwrap().is_empty());
    store.commit(schedule_command(Some(schedule_payload())),1).await.unwrap();
    let job=store.reconcile_reminders(schedule_now()).await.unwrap().remove(0);
    assert!(store.claim_reminder(&job.id,schedule_now()).await.unwrap().is_some());
    assert!(store.claim_reminder(&job.id,schedule_now()+chrono::Duration::seconds(44)).await.unwrap().is_none());
    assert!(store.claim_reminder(&job.id,schedule_now()+chrono::Duration::seconds(46)).await.unwrap().is_some());
    store.finish_reminder(&job.id,"submitted",None).await.unwrap();
    assert!(store.claim_reminder(&job.id,schedule_now()+chrono::Duration::seconds(47)).await.unwrap().is_none());
    assert_eq!(store.list_notification_events().await.unwrap().len(),1);
}
