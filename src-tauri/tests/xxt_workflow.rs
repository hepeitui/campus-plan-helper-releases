// SPDX-License-Identifier: AGPL-3.0-or-later
// 学习通工作流回归：以合成来源、内存安全存储和临时目录验证映射、确认保存与会话边界。
// 覆盖工作区根目录、核心复用、身份保护及来源更新策略，不连接真实账号或用户数据库。
use personal_campus_daily_helper::{local_store::{Identity,LocalStore},model::{Command,EntityKind,ImportDraft,Workspace},native_storage::{NativeStorage,SecureVault,StorageError},workspace_runtime::WorkspaceRuntime,xxt_client::{XxtRecord,XxtSnapshot},xxt_sync::{XxtSync,map_records_with_reminders}};
use std::{collections::HashMap,path::Path,sync::{Arc,Mutex}};
use serde_json::{json,Value};
use uuid::Uuid;
#[derive(Default)]
struct TestStorage{values:Mutex<HashMap<String,Vec<u8>>>,identities:Mutex<HashMap<Uuid,Identity>>,fail_store:std::sync::atomic::AtomicBool}
impl NativeStorage for TestStorage{
 // 按工作区复用测试设备身份，禁止新建时报告身份缺失。
 fn identity(&self,_:&Path,id:Uuid,allow_create:bool,_:bool)->Result<Identity,StorageError>{let mut identities=self.identities.lock().unwrap();if let Some(identity)=identities.get(&id){return Ok(identity.clone())}if !allow_create{return Err(StorageError("IDENTITY_MISSING"))}let identity=Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-secure-binding-01234567890123456789".into()};identities.insert(id,identity.clone());Ok(identity)}
 // 从内存模拟安全存储中读取指定键对应的数据。
 fn load(&self,_:&Path,key:&str)->Result<Option<Vec<u8>>,StorageError>{Ok(self.values.lock().unwrap().get(key).cloned())}
 // 模拟安全存储写入；开启故障时在更改原值之前返回错误。
 fn store(&self,_:&Path,key:&str,bytes:&[u8])->Result<(),StorageError>{if self.fail_store.load(std::sync::atomic::Ordering::SeqCst){return Err(StorageError("TEST_STORAGE_UNAVAILABLE"))}self.values.lock().unwrap().insert(key.into(),bytes.to_vec());Ok(())}
 // 删除测试安全存储中的一个键，用于验证断开连接后授权不再保留。
 fn remove(&self,_:&Path,key:&str)->Result<(),StorageError>{self.values.lock().unwrap().remove(key);Ok(())}
}
// 用指定来源编号构造同名、未完成的合成考试，便于比较记录身份。
fn exam(id:&str)->XxtRecord{XxtRecord{id:id.into(),title:"同名考试".into(),notes:"来源原文".into(),start:Some("2026-12-01T09:00:00+08:00".into()),due:Some("2026-12-01T11:00:00+08:00".into()),date:None,due_estimate:None,category:"exams".into(),url:"https://mooc1.chaoxing.com/exam-ans/exam/test/examcode/examlist?edition=1&nohead=0&fid=".into(),completed:false,source_completed:Some(false),source_closed:false}}
// 将测试来源记录映射成命令，创建并应用导入预览，返回保存后的工作区。
async fn import(store:&LocalStore,current:&Workspace,records:Vec<XxtRecord>,defaults:bool)->Workspace{let snapshot=XxtSnapshot{account_key:"fixture-account".into(),account_label:"Fixture".into(),records};let preview=store.preview_import(ImportDraft{workspace_id:current.workspace_id.clone(),generation:Uuid::new_v4().to_string(),fingerprint:"normalized-fixture".into(),commands:map_records_with_reminders(current,&snapshot,defaults)}).await.unwrap();store.apply_import(&preview.preview_id).await.unwrap()}
// 验证根目录设置显示当前默认路径，保存新路径不会立即迁移已打开的工作区。
#[tokio::test]
async fn workspace_root_settings_show_effective_default_and_preserve_pending_override(){
 let config=tempfile::tempdir().unwrap();let custom=tempfile::tempdir().unwrap();
 let storage=Arc::new(TestStorage::default());
 let runtime=WorkspaceRuntime::get_or_open(config.path().into(),storage.clone(),true).await.unwrap();
 let initial=runtime.current().await.unwrap();
 assert_eq!(runtime.global_root().unwrap(),Some(runtime.root.to_string_lossy().into_owned()));
 let custom_path=custom.path().canonicalize().unwrap();
 let saved=runtime.set_global_root(custom_path.to_string_lossy().into_owned()).await.unwrap();
 assert_eq!(runtime.global_root().unwrap(),Some(saved));
 assert_eq!(runtime.root,config.path().canonicalize().unwrap());
 assert_eq!(runtime.current().await.unwrap().workspace_id,initial.workspace_id);
 let same=WorkspaceRuntime::get_or_open(config.path().into(),storage,true).await.unwrap();
 assert!(Arc::ptr_eq(&runtime,&same));
 assert!(!custom.path().join("workspace-id").exists());
 assert!(config.path().join("workspace-id").is_file());
}
// 验证同一路径复用工作区实例与设备身份，且无界面启动不会创建空工作区。
#[tokio::test]
async fn xxt_singleton_preserves_store_identity_and_headless_never_creates_empty_workspace(){let root=tempfile::tempdir().unwrap();let backend=Arc::new(TestStorage::default());assert!(WorkspaceRuntime::get_or_open(root.path().into(),backend.clone(),false).await.is_err());assert!(!root.path().join("workspace-id").exists());let first=WorkspaceRuntime::get_or_open(root.path().into(),backend.clone(),true).await.unwrap();let second=WorkspaceRuntime::get_or_open(root.path().join("."),backend,false).await.unwrap();assert!(Arc::ptr_eq(&first,&second));assert!(Arc::ptr_eq(&*first.active.read().await,&*second.active.read().await));let initial=first.current().await.unwrap();assert_eq!(initial.device_id,second.current().await.unwrap().device_id);let mut changed=first.subscribe();first.invalidate();assert!(changed.changed().await.is_ok());assert_eq!(second.generation(),1);}
// 验证同名考试依靠来源编号区分，同步改期时保留本地提醒、备注、完成状态和删除记录。
#[tokio::test]
async fn xxt_exams_keep_stable_ids_and_never_refill_local_reminders(){let root=tempfile::tempdir().unwrap();let backend=Arc::new(TestStorage::default());let runtime=WorkspaceRuntime::get_or_open(root.path().into(),backend,true).await.unwrap();let current=runtime.current().await.unwrap();let store=runtime.expected(&current.workspace_id).await.unwrap();let saved=import(&store,&current,vec![exam("10:20:30"),exam("10:20:31")],true).await;let tasks:Vec<_>=saved.entities.iter().filter(|e|e.kind==EntityKind::Task).collect();assert_eq!(tasks.len(),2);assert_ne!(tasks[0].id,tasks[1].id);let task=tasks[0];let mut payload=task.versions[0].payload.clone().unwrap();assert_eq!(payload["reminders"].as_array().unwrap().len(),4);payload["reminders"]=json!([]);payload["status"]=json!("done");payload["notes"]=json!("本人备注");let baseline:Value=serde_json::from_str(payload["sourceStatus"].as_str().unwrap()).unwrap();assert!(baseline.get("start").is_some());assert_eq!(baseline["sourceCompleted"],false);let edited=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(payload)},task.revision).await.unwrap();let mut moved=exam(if baseline["title"]=="同名考试"{"10:20:30"}else{unreachable!()});moved.start=Some("2026-12-02T09:00:00+08:00".into());moved.due=Some("2026-12-02T11:00:00+08:00".into());let updated=import(&store,&edited,vec![moved,exam("10:20:31")],true).await;let same=updated.entities.iter().find(|e|e.id==task.id).unwrap();let value=same.versions[0].payload.as_ref().unwrap();assert_eq!(value["reminders"],json!([]));assert_eq!(value["status"],"done");assert_eq!(value["notes"],"本人备注");assert_eq!(updated.entities.iter().filter(|e|e.kind==EntityKind::Task).count(),2);let deleted=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:true,payload:None},same.revision).await.unwrap();let after=import(&store,&deleted,vec![exam("10:20:30"),exam("10:20:31")],true).await;assert!(after.entities.iter().find(|e|e.id==task.id).unwrap().versions[0].deleted);}
// 验证旧授权迁移不会扩大后台权限，且安全存储写入失败时保留旧授权。
#[tokio::test]
async fn xxt_legacy_grant_migrates_without_expanding_authorization_and_vault_failure_preserves_it(){let root=tempfile::tempdir().unwrap();let backend=Arc::new(TestStorage::default());let runtime=WorkspaceRuntime::get_or_open(root.path().into(),backend.clone(),true).await.unwrap();let id=runtime.current().await.unwrap().workspace_id;let key=format!("xxt:{id}");let legacy=json!({"status":{"connected":true,"enabled":true,"intervalMinutes":60,"categories":["assignments"],"lastSuccess":null,"lastError":null,"accountLabel":"Fixture"},"account":"fixture-account","cookies":[],"applied":true});backend.values.lock().unwrap().insert(key.clone(),serde_json::to_vec(&legacy).unwrap());backend.fail_store.store(true,std::sync::atomic::Ordering::SeqCst);let vault=SecureVault::new(runtime.root.clone(),backend.clone());let failed=XxtSync::new(runtime.clone(),vault.clone());assert!(failed.status().await.is_err());assert_eq!(serde_json::from_slice::<Value>(&backend.values.lock().unwrap()[&key]).unwrap(),legacy);backend.fail_store.store(false,std::sync::atomic::Ordering::SeqCst);let service=XxtSync::new(runtime,vault);let status=service.status().await.unwrap();assert!(status.remembered);assert_eq!(status.categories,vec!["assignments"]);let persisted:Value=serde_json::from_slice(&backend.values.lock().unwrap()[&key]).unwrap();assert_eq!(persisted["version"],2);assert_eq!(persisted["withDefaultReminders"],false);assert!(Uuid::parse_str(persisted["grantId"].as_str().unwrap()).is_ok());assert!(persisted["nextRunAt"].is_string());assert!(service.background_grant().await.unwrap().is_none());service.configure(false,60).await.unwrap();let revoked:Value=serde_json::from_slice(&backend.values.lock().unwrap()[&key]).unwrap();assert_ne!(persisted["grantId"],revoked["grantId"]);service.disconnect().await.unwrap();assert!(!backend.values.lock().unwrap().contains_key(&key));assert!(!service.status().await.unwrap().connected);}

// 验证手工待办、导入作业与考试都以任务保存和导出，重复导入不产生额外记录。
#[tokio::test]
async fn manual_and_xxt_assignments_and_exams_share_only_the_task_runtime_kind() {
    let root=tempfile::tempdir().unwrap();
    let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-canonical-binding-01234567890123456789".into()}).await.unwrap();
    let manual=store.commit(Command{id:"manual".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"手动日程","status":"todo","date":"2026-12-01","location":"A"}))},0).await.unwrap();
    let mut assignment=exam("assignment");
    assignment.category="assignments".into();
    let saved=import(&store,&manual,vec![assignment,exam("exam")],true).await;
    assert_eq!(saved.entities.iter().filter(|entity|entity.kind==EntityKind::Task).count(),3);
    assert!(!saved.entities.iter().any(|entity|entity.kind==EntityKind::Event));
    let snapshot=personal_campus_daily_helper::sync::snapshot::SyncSnapshot::from_workspace(&saved).unwrap();
    assert!(!snapshot.entities().iter().any(|entity|entity.kind==EntityKind::Event));
    let repeated=import(&store,&saved,vec![{
        let mut record=exam("assignment"); record.category="assignments".into(); record
    },exam("exam")],true).await;
    assert_eq!(saved.entities,repeated.entities);
}

// 验证估算截止时间可保存、校验并升级为明确时间，同时不覆盖用户自行修改的日期和提醒。
#[tokio::test]
async fn estimated_deadlines_persist_upgrade_and_preserve_local_dates() {
    use personal_campus_daily_helper::xxt_client::{DueEstimate,EstimateBasis,EstimatePrecision};
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-estimates-binding-01234567890123456789".into()}).await.unwrap();
    let empty=store.load_workspace(&workspace).await.unwrap();
    let mut record=exam("estimate"); record.category="assignments".into(); record.start=None;
    record.due=Some("2027-01-02T00:50:00+08:00".into());
    record.due_estimate=Some(DueEstimate{value:record.due.clone().unwrap(),observed_at:"2026-12-30T15:00:37Z".into(),precision:EstimatePrecision::Minute,basis:EstimateBasis::Server,remaining:"剩余49小时50分钟".into()});
    let saved=import(&store,&empty,vec![record.clone()],true).await;
    let task=saved.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
    let task_id=task.id.clone(); let payload=task.versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["reminders"],json!([])); assert_eq!(payload["dueEstimate"]["remaining"],"剩余49小时50分钟");
    let mut stale=payload.clone(); stale["due"]=json!("2027-01-09T00:50:00+08:00");
    assert!(store.commit(Command{id:task_id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(stale)},task.revision).await.is_err());
    let loaded=store.load_workspace(&workspace).await.unwrap();
    assert_eq!(loaded.entities.iter().find(|e|e.id==task_id).unwrap().versions[0].payload.as_ref().unwrap()["dueEstimate"],payload["dueEstimate"]);
    personal_campus_daily_helper::sync::snapshot::SyncSnapshot::from_workspace(&loaded).unwrap();
    let mut unknown=record.clone(); unknown.due=None; unknown.due_estimate=None;
    let retained=import(&store,&loaded,vec![unknown],true).await;
    let retained_task=retained.entities.iter().find(|e|e.id==task_id).unwrap();
    assert_eq!(retained_task.versions[0].payload.as_ref().unwrap()["dueEstimate"],payload["dueEstimate"]);
    let mut explicit=record.clone(); explicit.due=Some("2027-01-03T18:00:00+08:00".into()); explicit.due_estimate=None;
    let upgraded=import(&store,&retained,vec![explicit.clone()],true).await;
    let task=upgraded.entities.iter().find(|e|e.id==task_id).unwrap();
    let mut edited=task.versions[0].payload.clone().unwrap();
    assert_eq!(edited["due"],"2027-01-03T18:00:00+08:00"); assert!(edited["dueEstimate"].is_null()); assert_eq!(edited["reminders"],json!([]));
    edited["due"]=json!("2027-01-04T12:00:00+08:00"); edited["reminders"]=json!([{"minutesBefore":30}]);
    let local=store.commit(Command{id:task_id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(edited)},task.revision).await.unwrap();
    explicit.due=Some("2027-01-05T18:00:00+08:00".into());
    let merged=import(&store,&local,vec![explicit],true).await;
    let task=merged.entities.iter().find(|e|e.id==task_id).unwrap(); let payload=task.versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["due"],"2027-01-04T12:00:00+08:00"); assert_eq!(payload["reminders"],json!([{"minutesBefore":30}])); assert!(payload.get("dueEstimate").is_none_or(Value::is_null));
    record.id="day-estimate".into(); record.date=Some("2027-01-01".into()); record.due=None;
    record.due_estimate.as_mut().unwrap().value="2027-01-01".into(); record.due_estimate.as_mut().unwrap().precision=EstimatePrecision::Day;
    let day=import(&store,&merged,vec![record],true).await;
    let task=day.entities.iter().find(|e|e.kind==EntityKind::Task&&e.id!=task_id).unwrap(); let payload=task.versions[0].payload.clone().unwrap();
    assert_eq!(payload["date"],"2027-01-01"); assert!(payload["due"].is_null());
    personal_campus_daily_helper::sync::snapshot::SyncSnapshot::from_workspace(&day).unwrap();
    for mutate in [
        json!({"value":"2027-01-02","observedAt":"2026-12-30T15:00:37Z","precision":"day","basis":"server","remaining":"剩余2天"}),
        json!({"value":"2027-01-01","observedAt":"invalid","precision":"day","basis":"server","remaining":"剩余2天"}),
        json!({"value":"2027-01-01","observedAt":"2026-12-30T15:00:37Z","precision":"week","basis":"server","remaining":"剩余2天"}),
        json!({"value":"2027-01-01","observedAt":"2026-12-30T15:00:37Z","precision":"day","basis":"server","remaining":"剩余2天","extra":true}),
    ] {
        let mut invalid=payload.clone(); invalid["dueEstimate"]=mutate;
        let mut corrupted=day.clone();
        corrupted.entities.iter_mut().find(|e|e.id==task.id).unwrap().versions[0].payload.as_mut().unwrap()["dueEstimate"]=invalid["dueEstimate"].clone();
        assert!(personal_campus_daily_helper::sync::snapshot::SyncSnapshot::from_workspace(&corrupted).is_err());
        assert!(store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(invalid)},task.revision).await.is_err());
    }
    let mut edited=payload.clone(); edited["date"]=json!("2027-01-10"); edited.as_object_mut().unwrap().remove("dueEstimate");
    let local=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(edited)},task.revision).await.unwrap();
    let mut explicit=exam("day-estimate"); explicit.category="assignments".into(); explicit.start=None;
    let preserved=import(&store,&local,vec![explicit],true).await;
    let payload=preserved.entities.iter().find(|e|e.id==task.id).unwrap().versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["date"],"2027-01-10"); assert!(payload["due"].is_null()); assert!(payload.get("dueEstimate").is_none_or(Value::is_null));
}

// 验证缺少有效时间的作业和考试不会新增或改动任务，但公告和只给日期的记录仍可导入。
#[tokio::test]
async fn untimed_assignments_and_exams_are_ignored_without_changing_manual_tasks_or_notices() {
    use personal_campus_daily_helper::xxt_client::{DueEstimate,EstimateBasis,EstimatePrecision};
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-untimed-binding-01234567890123456789".into()}).await.unwrap();
    let manual=store.commit(Command{id:"manual".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"Manual without dates","status":"todo"}))},0).await.unwrap();
    let mut old=exam("legacy-untimed"); old.category="assignments".into();
    let mut local=old.clone(); local.id="locally-dated".into();
    let seed=XxtSnapshot{account_key:"fixture-account".into(),account_label:"Fixture".into(),records:vec![old.clone(),local.clone()]};
    // 重建应用跳过策略之前保存的记录，其中包含一份没有日期的来源基准数据。
    let mut commands=map_records_with_reminders(&manual,&seed,false);
    for command in commands.iter_mut().filter(|command|command.kind==EntityKind::Task) {
        let payload=command.payload.as_mut().unwrap();
        payload["start"]=Value::Null; payload["due"]=Value::Null;
        let mut baseline:Value=serde_json::from_str(payload["sourceStatus"].as_str().unwrap()).unwrap();
        baseline["start"]=Value::Null; baseline["due"]=Value::Null;
        payload["sourceStatus"]=json!(baseline.to_string());
    }
    let preview=store.preview_import(ImportDraft{workspace_id:workspace.clone(),generation:"legacy".into(),fingerprint:"legacy".into(),commands}).await.unwrap();
    let saved=store.apply_import(&preview.preview_id).await.unwrap();
    let local_binding=saved.entities.iter().find(|entity|entity.kind==EntityKind::SourceBinding&&entity.versions[0].payload.as_ref().unwrap()["businessKey"]=="assignments:locally-dated").unwrap();
    let local_id=local_binding.versions[0].payload.as_ref().unwrap()["entityId"].as_str().unwrap();
    let task=saved.entities.iter().find(|entity|entity.id==local_id).unwrap();
    let mut payload=task.versions[0].payload.clone().unwrap(); payload["date"]=json!("2026-12-09"); payload["title"]=json!("My local title");
    let edited=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(payload)},task.revision).await.unwrap();
    old.start=None; old.due=None; old.title="Ignored source change".into();
    local.start=None; local.due=None; local.title="Also ignored".into();
    let mut absent=old.clone(); absent.id="new-absent".into();
    let mut empty=old.clone(); empty.id="new-empty".into(); empty.start=Some(String::new()); empty.due=Some(" \t".into()); empty.date=Some(String::new());
    let ignored=vec![old,local,absent,empty];
    let unchanged=import(&store,&edited,ignored.clone(),true).await;
    assert_eq!(unchanged.entities,edited.entities);
    let mut notice=exam("notice"); notice.category="notices".into(); notice.start=None; notice.due=None;
    let mut untimed_exam=exam("untimed-exam"); untimed_exam.start=None; untimed_exam.due=None;
    let mut dated=exam("dated-assignment"); dated.category="assignments".into();
    let mut day=dated.clone(); day.id="day-only".into(); day.start=None; day.due=None; day.date=Some("2026-12-03".into());
    day.due_estimate=Some(DueEstimate{value:"2026-12-03".into(),observed_at:"2026-12-01T00:00:00Z".into(),precision:EstimatePrecision::Day,basis:EstimateBasis::Server,remaining:"剩余2天".into()});
    let mut start_only=dated.clone(); start_only.id="start-only".into(); start_only.due=None;
    let mut records=ignored; records.extend([notice,untimed_exam,dated.clone(),day,start_only]);
    let imported=import(&store,&unchanged,records,true).await;
    assert_eq!(imported.entities.iter().filter(|entity|entity.kind==EntityKind::Task).count(),7);
    for entity in &edited.entities {assert_eq!(imported.entities.iter().find(|saved|saved.id==entity.id).unwrap(),entity);}
    let day_binding=imported.entities.iter().find(|entity|entity.kind==EntityKind::SourceBinding&&entity.versions[0].payload.as_ref().unwrap()["businessKey"]=="assignments:day-only").unwrap();
    let day_id=day_binding.versions[0].payload.as_ref().unwrap()["entityId"].as_str().unwrap();
    let day_payload=imported.entities.iter().find(|entity|entity.id==day_id).unwrap().versions[0].payload.as_ref().unwrap();
    assert_eq!(day_payload["date"],"2026-12-03"); assert_eq!(day_payload["dueEstimate"]["precision"],"day");
    dated.title="Updated dated assignment".into();
    let updated=import(&store,&imported,vec![dated],true).await;
    assert!(updated.entities.iter().any(|entity|entity.kind==EntityKind::Task&&entity.versions[0].payload.as_ref().unwrap()["title"]=="Updated dated assignment"));
    assert_eq!(updated.entities.iter().find(|entity|entity.id=="manual").unwrap(),edited.entities.iter().find(|entity|entity.id=="manual").unwrap());
}

// 验证来源提交状态可完成已有和新导入的任务，不会覆盖本地编辑、重开已完成任务或复活已删除任务。
#[tokio::test]
async fn submission_sync_completes_existing_and_new_tasks_without_resurrection_or_local_field_loss() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-submission-binding-01234567890123456789".into()}).await.unwrap();
    let empty=store.load_workspace(&workspace).await.unwrap();
    let mut record=exam("submission");
    record.start=Some((chrono::Utc::now()+chrono::Duration::days(1)).to_rfc3339());
    record.due=Some((chrono::Utc::now()+chrono::Duration::days(2)).to_rfc3339());
    let saved=import(&store,&empty,vec![record.clone()],true).await;
    let task=saved.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
    let id=task.id.clone();let mut local=task.versions[0].payload.clone().unwrap();
    local["title"]=json!("My title");local["notes"]=json!("My notes");local["status"]=json!("in_progress");
    local["due"]=json!((chrono::Utc::now()+chrono::Duration::days(3)).to_rfc3339());local["reminders"]=json!([]);
    let edited=store.commit(Command{id:id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(local.clone())},task.revision).await.unwrap();
    record.source_completed=Some(true);record.completed=true;record.title="Platform title".into();
    let mut fresh=record.clone();fresh.id="new-submitted".into();
    let completed=import(&store,&edited,vec![record.clone(),fresh],true).await;
    let task=completed.entities.iter().find(|e|e.id==id).unwrap();let payload=task.versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["status"],"done");
    for key in ["title","notes","due","reminders"] {assert_eq!(payload[key],local[key]);}
    let baseline:Value=serde_json::from_str(payload["sourceStatus"].as_str().unwrap()).unwrap();
    assert_eq!(baseline["title"],"Platform title");assert_eq!(baseline["sourceCompleted"],true);
    assert!(completed.entities.iter().filter(|e|e.kind==EntityKind::Task).all(|e|e.versions[0].payload.as_ref().unwrap()["status"]=="done"));
    record.source_completed=Some(false);record.completed=false;
    let pending=import(&store,&completed,vec![record.clone()],true).await;
    let task=pending.entities.iter().find(|e|e.id==id).unwrap();
    assert_eq!(task.versions[0].payload.as_ref().unwrap()["status"],"done");
    let deleted=store.commit(Command{id:id.clone(),kind:EntityKind::Task,deleted:true,payload:None},task.revision).await.unwrap();
    record.source_completed=Some(true);record.completed=true;
    let repeated=import(&store,&deleted,vec![record],true).await;
    assert!(repeated.entities.iter().find(|e|e.id==id).unwrap().versions[0].deleted);
}

// 验证过旧或无日期的来源只能把已有任务标为完成，不会导入新任务或改动其他字段。
#[tokio::test]
async fn old_and_undated_sources_only_complete_saved_tasks_and_never_import_new_ones() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"test-cutoff-binding-01234567890123456789".into()}).await.unwrap();
    let empty=store.load_workspace(&workspace).await.unwrap();
    let mut record=exam("existing");
    record.start=Some((chrono::Utc::now()+chrono::Duration::days(1)).to_rfc3339());
    record.due=Some((chrono::Utc::now()+chrono::Duration::days(2)).to_rfc3339());
    let saved=import(&store,&empty,vec![record.clone()],true).await;
    let task=saved.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();let original=task.versions[0].payload.clone().unwrap();let id=task.id.clone();
    record.start=Some((chrono::Utc::now()-chrono::Duration::days(10)).to_rfc3339());
    record.due=Some((chrono::Utc::now()-chrono::Duration::days(8)).to_rfc3339());record.title="Ignored old title".into();
    let mut new=record.clone();new.id="never-import".into();
    assert_eq!(import(&store,&saved,vec![record.clone(),new.clone()],true).await.entities,saved.entities);
    record.source_completed=Some(true);record.completed=true;new.source_completed=Some(true);new.completed=true;
    let completed=import(&store,&saved,vec![record.clone(),new.clone()],true).await;
    assert_eq!(completed.entities.iter().filter(|e|e.kind==EntityKind::Task).count(),1);
    let task=completed.entities.iter().find(|e|e.id==id).unwrap();let payload=task.versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["status"],"done");
    for key in ["title","notes","start","due","reminders"] {assert_eq!(payload[key],original[key]);}
    let mut reopened=payload.clone();reopened["status"]=json!("todo");
    let local=store.commit(Command{id:id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(reopened)},task.revision).await.unwrap();
    record.start=None;record.due=None;new.start=None;new.due=None;
    let untimed=import(&store,&local,vec![record,new],true).await;
    assert_eq!(untimed.entities.iter().filter(|e|e.kind==EntityKind::Task).count(),1);
    assert_eq!(untimed.entities.iter().find(|e|e.id==id).unwrap().versions[0].payload.as_ref().unwrap()["status"],"done");
}

// 验证仅有会话 Cookie 的授权不会报告密码续期能力，断开连接也不删除已导入任务。
#[tokio::test]
async fn cookie_only_grant_never_claims_password_renewal_and_disconnect_keeps_imported_tasks(){
 let root=tempfile::tempdir().unwrap();let backend=Arc::new(TestStorage::default());
 let runtime=WorkspaceRuntime::get_or_open(root.path().into(),backend.clone(),true).await.unwrap();
 let current=runtime.current().await.unwrap();let id=current.workspace_id.clone();let store=runtime.expected(&id).await.unwrap();
 let before=import(&store,&current,vec![exam("legacy-import")],true).await;
 let key=format!("xxt:{id}");
 backend.values.lock().unwrap().insert(key.clone(),serde_json::to_vec(&json!({"version":2,"grantId":"legacy-cookie","status":{"connected":true,"remembered":true,"credentialsSaved":true,"enabled":false,"intervalMinutes":60,"categories":["exams"],"lastSuccess":null,"lastError":null,"accountLabel":"Fixture"},"account":"fixture-account","cookies":[],"applied":true})).unwrap());
 let service=XxtSync::new(runtime.clone(),SecureVault::new(runtime.root.clone(),backend.clone()));
 let status=service.status().await.unwrap();assert!(status.connected);assert!(status.remembered);assert!(!status.credentials_saved);
 service.disconnect().await.unwrap();assert!(!backend.values.lock().unwrap().contains_key(&key));
 assert_eq!(runtime.current().await.unwrap(),before);
}
