// SPDX-License-Identifier: AGPL-3.0-or-later
// 离线记录包覆盖回归：在临时 SQLite 与合成凭据后端上执行导出、解析和完整替换。
// 验证遗漏删除、学习通过滤、身份保留、过期预览、失败回滚及日程提醒更新边界。
use personal_campus_daily_helper::{backup::{format::{self,TransferCredentials},restore},local_store::{Identity,LocalStore},model::{Command,EntityKind},native_storage::{NativeStorage,SecureVault,StorageError},sync::snapshot::SyncSnapshot};
use serde_json::json;
use std::{collections::HashMap,path::Path,sync::{Arc,Mutex,atomic::{AtomicBool,AtomicUsize,Ordering}}};
use uuid::Uuid;
#[derive(Default)]
struct Vault { values:Mutex<HashMap<String,Vec<u8>>>,reads:AtomicUsize,writes:AtomicUsize,fail:AtomicBool }
impl NativeStorage for Vault {
 // 记录包测试另外提供设备身份，意外从此凭据库读取身份会立即失败。
 fn identity(&self,_:&Path,_:Uuid,_:bool,_:bool)->Result<Identity,StorageError>{unreachable!()}
 // 统计凭据读取次数，并返回指定槽中的合成字节。
 fn load(&self,_:&Path,key:&str)->Result<Option<Vec<u8>>,StorageError>{self.reads.fetch_add(1,Ordering::SeqCst);Ok(self.values.lock().unwrap().get(key).cloned())}
 // 统计凭据写入尝试；模拟后端失败时不更改已有值。
 fn store(&self,_:&Path,key:&str,bytes:&[u8])->Result<(),StorageError>{self.writes.fetch_add(1,Ordering::SeqCst);if self.fail.load(Ordering::SeqCst){return Err(StorageError("SYNTHETIC_VAULT_FAILURE"));}self.values.lock().unwrap().insert(key.into(),bytes.to_vec());Ok(())}
 // 从内存凭据库清除指定槽，供记录包测试模拟删除。
 fn remove(&self,_:&Path,key:&str)->Result<(),StorageError>{self.values.lock().unwrap().remove(key);Ok(())}
}
// 为各个临时工作区生成互相独立的设备标识和安全绑定。
fn identity()->Identity{Identity{device_id:Uuid::new_v4().to_string(),secure_binding:Uuid::new_v4().to_string()}}
// 按传入状态构造固定记录的写入命令，便于比较覆盖前后的版本。
fn task(status:&str)->Command{Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":"task","title":"Synthetic transfer task","status":status}))}}
// 提供仅供旧记录包兼容测试使用的合成账号凭据。
fn credentials()->TransferCredentials{TransferCredentials{username:"synthetic-user".into(),password:"synthetic-password-only".into()}}
// 将当前工作区的快照编码成可用于覆盖导入的离线记录包。
fn package(workspace:&personal_campus_daily_helper::model::Workspace)->Vec<u8>{format::encode_transfer(&SyncSnapshot::from_workspace(workspace).unwrap()).unwrap()}
// 验证旧包里的凭据不会随记录恢复，预览过期时也不会覆盖之后的编辑。
#[tokio::test]
async fn legacy_credentials_are_discarded_and_stale_replacement_preserves_state(){
 let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
 let saved=store.commit(task("todo"),0).await.unwrap();
 let bytes=package(&saved);
 assert!(!std::str::from_utf8(&bytes).unwrap().contains("credentials"));
 let mut legacy:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
 legacy["credentials"]=serde_json::to_value(credentials()).unwrap();
 let body=format::decode_transfer(&serde_json::to_vec(&legacy).unwrap()).unwrap();
 assert!(body.includes_xxt_information());
 let edited=store.commit(task("done"),1).await.unwrap();
 assert!(restore::apply(&store,body,saved.workspace_revision).await.is_err());
 assert_eq!(store.load_workspace(&id).await.unwrap(),edited);
 let restored=restore::apply(&store,format::decode_transfer(&serde_json::to_vec(&legacy).unwrap()).unwrap(),edited.workspace_revision).await.unwrap();
 assert_eq!(restored.entities[0].versions,saved.entities[0].versions);
}
// 验证覆盖导入移除包内未包含的记录、保留本机身份，且不创建包内工作区或影响其他数据。
#[tokio::test]
async fn replacement_removes_omissions_keeps_local_identity_and_never_creates_imported_workspace(){
 let left=tempfile::tempdir().unwrap();let right=tempfile::tempdir().unwrap();let local_id=Uuid::new_v4().to_string();let remote_id=Uuid::new_v4().to_string();let local_identity=identity();
 let a=LocalStore::open(left.path(),&local_id,local_identity.clone()).await.unwrap();let b=LocalStore::open(right.path(),&remote_id,identity()).await.unwrap();
 let initial=a.commit(task("done"),0).await.unwrap();
 let old=a.commit(Command{id:"old-only".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":"old-only","title":"remove me","status":"todo"}))},0).await.unwrap();
 let remote=b.commit(task("todo"),0).await.unwrap();let bytes=package(&remote);
 std::fs::write(left.path().join("unrelated.txt"),"untouched").unwrap();
 let other_id=Uuid::new_v4().to_string();let other=LocalStore::open(left.path(),&other_id,identity()).await.unwrap();let other_saved=other.commit(task("done"),0).await.unwrap();
 let result=restore::apply(&a,format::decode_transfer(&bytes).unwrap(),old.workspace_revision).await.unwrap();
 assert_eq!(result.workspace_id,local_id);assert_eq!(result.device_id,local_identity.device_id);
 assert_eq!(result.entities.len(),1);assert_eq!(result.entities[0].versions,remote.entities[0].versions);
 assert!(result.entities[0].revision>initial.entities[0].revision);
 assert_eq!(std::fs::read_to_string(left.path().join("unrelated.txt")).unwrap(),"untouched");
 assert_eq!(other.load_workspace(&other_id).await.unwrap(),other_saved);
 assert!(!left.path().join("workspaces").join(remote_id).exists());
 let edited=a.commit(task("done"),result.entities[0].revision).await.unwrap();
 let version=&edited.entities[0].versions[0];
 assert!(version.version_id.starts_with(&local_identity.device_id));
 assert_eq!(version.clock[&remote.device_id],remote.entities[0].versions[0].clock[&remote.device_id]);
 // 用户可通过明确执行第二次覆盖，有意恢复较早的业务状态。
 let replayed=restore::apply(&a,format::decode_transfer(&package(&old)).unwrap(),edited.workspace_revision).await.unwrap();
 assert_eq!(replayed.entities.len(),2);
}
// 验证记录包解析拒绝旧加密备份，导出则过滤学习通的并发版本及删除标记。
#[test]
fn encrypted_legacy_packages_are_rejected_and_all_xxt_heads_and_tombstones_are_filtered(){
 let workspace=Uuid::new_v4();let a=Uuid::new_v4();let b=Uuid::new_v4();
 // 构造带指定设备时钟的版本，模拟多个设备各自保存的来源绑定。
 let version=|device:Uuid,n:u64,payload:serde_json::Value|json!({"versionId":format!("{device}:{n}"),"clock":{(device.to_string()):n},"deleted":false,"payload":payload});
 let snapshot:SyncSnapshot=serde_json::from_value(json!({"format":2,"workspaceId":workspace,"entities":[
 {"id":"binding","kind":"source_binding","versions":[version(a,1,json!({"id":"binding","platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":"a".repeat(64),"entityId":"one","businessKey":"one"})),version(b,1,json!({"id":"binding","platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":"a".repeat(64),"entityId":"two","businessKey":"two"}))]},
 {"id":"one","kind":"task","versions":[version(a,2,json!({"id":"one","title":"one","status":"todo"}))]},
 {"id":"two","kind":"task","versions":[version(a,3,json!({"id":"two","title":"two","status":"done"}))]},
 {"id":"xxt-deleted","kind":"task","versions":[{"versionId":format!("{a}:4"),"clock":{(a.to_string()):4},"deleted":true,"payload":null}]},
 {"id":"local","kind":"task","versions":[version(a,5,json!({"id":"local","title":"keep","status":"todo"}))]}
 ]})).unwrap();
 assert!(snapshot.includes_xxt());let filtered=snapshot.without_xxt();assert_eq!(filtered.entities().len(),1);assert_eq!(filtered.entities()[0].id,"local");
 let Err(error)=format::decode_transfer(b"CPLBAK01legacy encrypted package") else {panic!("expected rejection")};
 assert_eq!(error.to_string(),"LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED");
 let bytes=format::encode_transfer(&snapshot).unwrap();let opened=format::decode_transfer(&bytes).unwrap();assert!(opened.credentials.is_none());assert_eq!(opened.snapshot.entities().len(),1);
}

// 验证覆盖导入会清除本地来源任务，并过滤仅靠本地绑定识别的旧包墓碑。
#[tokio::test]
async fn excluding_xxt_removes_old_source_tasks_and_incoming_tombstones(){
 let root=tempfile::tempdir().unwrap();let remote_root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
 let local=LocalStore::open(root.path(),&id,identity()).await.unwrap();let remote=LocalStore::open(remote_root.path(),&id,identity()).await.unwrap();
 local.commit(Command{id:"source-task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":"source-task","title":"Synthetic source","status":"done","sourceId":"binding"}))},0).await.unwrap();
 let original=local.commit(Command{id:"binding".into(),kind:EntityKind::SourceBinding,deleted:false,payload:Some(json!({"id":"binding","platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":"a".repeat(64),"entityId":"source-task","businessKey":"synthetic-task"}))},0).await.unwrap();
 let imported=remote.replace_preview(&SyncSnapshot::from_workspace(&original).unwrap(),0).await.unwrap();
 let task_revision=imported.entities.iter().find(|e|e.id=="source-task").unwrap().revision;
 remote.commit(Command{id:"source-task".into(),kind:EntityKind::Task,deleted:true,payload:None},task_revision).await.unwrap();
 let binding_revision=imported.entities.iter().find(|e|e.id=="binding").unwrap().revision;
 let deleted=remote.commit(Command{id:"binding".into(),kind:EntityKind::SourceBinding,deleted:true,payload:None},binding_revision).await.unwrap();
 let bytes=serde_json::to_vec(&json!({"format":1,"snapshot":SyncSnapshot::from_workspace(&deleted).unwrap()})).unwrap();
 let incoming=format::decode_transfer(&bytes).unwrap();
 assert_eq!(incoming.snapshot.entities().iter().map(|e|e.id.as_str()).collect::<Vec<_>>(),["binding","source-task"]);
 assert!(incoming.snapshot.entities().iter().all(|e|e.versions[0].deleted));
 let result=restore::apply(&local,incoming,original.workspace_revision).await.unwrap();
 assert!(result.entities.is_empty());
}

// 构造带提前提醒的跨午夜日程，用标题区分本地与包内记录。
fn schedule(title:&str)->Command {
 Command{id:"personal".into(),kind:EntityKind::Schedule,deleted:false,payload:Some(json!({
  "id":"personal","title":title,"start":"2026-12-01T23:30:00+08:00","end":"2026-12-02T00:30:00+08:00",
  "location":"Synthetic room","notes":"Private note","reminders":[{"minutesBefore":10}]
 }))}
}

// 验证用记录包替换日程后会更新提醒，导入空包时会清除日程和提醒。
#[tokio::test]
async fn schedules_replace_previous_state_and_refresh_reminders(){
 let left=tempfile::tempdir().unwrap();let right=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
 let a=LocalStore::open(left.path(),&id,identity()).await.unwrap();let b=LocalStore::open(right.path(),&id,identity()).await.unwrap();
 let initial=a.commit(schedule("Old local schedule"),0).await.unwrap();
 let now=chrono::DateTime::parse_from_rfc3339("2026-12-01T23:00:00+08:00").unwrap().with_timezone(&chrono::Utc);
 assert_eq!(a.reconcile_reminders(now).await.unwrap()[0].state,"pending");
 let remote=b.commit(schedule("Replacement schedule"),0).await.unwrap();
 let restored=restore::apply(&a,format::decode_transfer(&package(&remote)).unwrap(),initial.workspace_revision).await.unwrap();
 assert_eq!(restored.entities[0].versions,remote.entities[0].versions);
 assert_eq!(a.reconcile_reminders(now).await.unwrap()[0].state,"pending");
 let empty:SyncSnapshot=serde_json::from_value(json!({"format":3,"workspaceId":Uuid::new_v4(),"entities":[]})).unwrap();
 let cleared=restore::apply(&a,format::TransferBody{format:1,snapshot:empty,credentials:None},restored.workspace_revision).await.unwrap();
 assert!(cleared.entities.is_empty());assert!(a.reconcile_reminders(now).await.unwrap().is_empty());
}

// 验证记录包解码拒绝额外字段、超限正文及不完整的旧凭据。
#[test]
fn package_rejects_unknown_fields_oversize_and_bad_credentials(){
 let empty:SyncSnapshot=serde_json::from_value(json!({"format":3,"workspaceId":Uuid::new_v4(),"entities":[]})).unwrap();
 let bytes=format::encode_transfer(&empty).unwrap();
 let mut body:serde_json::Value=serde_json::from_slice(&bytes).unwrap();body["unexpected"]=json!(true);
 assert!(format::decode_transfer(&serde_json::to_vec(&body).unwrap()).is_err());
 assert!(format::decode_transfer(&vec![b' ';format::MAX_BODY_BYTES+1]).is_err());
 let mut invalid:serde_json::Value=serde_json::from_slice(&bytes).unwrap();invalid["credentials"]=json!({"username":"","password":"secret"});
 assert!(format::decode_transfer(&serde_json::to_vec(&invalid).unwrap()).is_err());
}

// 验证数据库写入失败时，覆盖操作不会留下半套删除结果或改变原有凭据。
#[tokio::test]
async fn failed_sqlite_replacement_rolls_back_deletions_and_credentials(){
 let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
 let original=store.commit(task("done"),0).await.unwrap();let bytes=package(&original);
 let backend=Arc::new(Vault::default());let vault=SecureVault::new(root.path().into(),backend);let slot=format!("transfer-credentials-{id}");
 let old=serde_json::to_vec(&TransferCredentials{username:"old".into(),password:"old-private".into()}).unwrap();vault.store(&slot,&old).unwrap();
 let options=sqlx::sqlite::SqliteConnectOptions::new().filename(root.path().join("workspaces").join(&id).join("planner.sqlite3"));
 let connection=sqlx::SqlitePool::connect_with(options).await.unwrap();
 sqlx::query("CREATE TRIGGER synthetic_write_failure BEFORE INSERT ON entities BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END").execute(&connection).await.unwrap();
 assert!(restore::apply(&store,format::decode_transfer(&bytes).unwrap(),original.workspace_revision).await.is_err());
 assert_eq!(store.load_workspace(&id).await.unwrap(),original);
 assert_eq!(vault.load(&slot).unwrap().unwrap(),old);
}


// 验证导出会过滤旧格式的学习通考试，却保留手工建立的考试。
#[test]
fn legacy_learning_events_are_removed_without_dropping_personal_exams(){
 let workspace=Uuid::new_v4();let device=Uuid::new_v4();
 // 为同一设备构造旧事件版本，用来对比有来源和无来源的考试。
 let version=|n:u64,payload:serde_json::Value|json!({"versionId":format!("{device}:{n}"),"clock":{(device.to_string()):n},"deleted":false,"payload":payload});
 let snapshot:SyncSnapshot=serde_json::from_value(json!({"format":1,"workspaceId":workspace,"entities":[
  {"id":"legacy-learning","kind":"event","versions":[version(1,json!({"title":"source exam","date":"2026-12-01","eventType":"exam","sourceId":"xxt-course-exam"}))]},
  {"id":"personal-exam","kind":"event","versions":[version(2,json!({"title":"personal exam","date":"2026-12-01","eventType":"exam"}))]}
 ]})).unwrap();
 let exported=format::decode_transfer(&format::encode_transfer(&snapshot).unwrap()).unwrap();
 assert_eq!(exported.snapshot.entities().iter().map(|e|e.id.as_str()).collect::<Vec<_>>(),vec!["personal-exam"]);
 assert_eq!(exported.snapshot.entities()[0].versions[0].payload.as_ref().unwrap()["legacyEventType"],"exam");
}

// 验证普通编辑可改任务状态或删除任务，但不能新增、改写或挪用学习通来源绑定。
#[tokio::test]
async fn generic_editor_rejects_new_or_retargeted_learning_provenance(){
 let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
 store.commit(Command{id:"binding".into(),kind:EntityKind::SourceBinding,deleted:false,payload:Some(json!({"id":"binding","platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":"a".repeat(64),"entityId":"task","businessKey":"exams:one"}))},0).await.unwrap();
 let mut learning=task("todo");learning.payload.as_mut().unwrap()["sourceId"]=json!("binding");
 let saved=store.commit(learning.clone(),0).await.unwrap();
 let snapshot=SyncSnapshot::from_workspace(&saved).unwrap();
 learning.payload.as_mut().unwrap()["status"]=json!("done");
 assert!(snapshot.permits_local_edit(&learning));
 learning.payload.as_mut().unwrap()["sourceId"]=json!("other");
 assert!(!snapshot.permits_local_edit(&learning));
 learning.id="forged".into();learning.payload.as_mut().unwrap()["id"]=json!("forged");learning.payload.as_mut().unwrap()["sourceId"]=json!("binding");
 assert!(!snapshot.permits_local_edit(&learning));
 let mut manual=task("todo");manual.id="manual".into();manual.payload.as_mut().unwrap()["id"]=json!("manual");
 assert!(snapshot.permits_local_edit(&manual));
 assert!(snapshot.permits_local_edit(&Command{id:"task".into(),kind:EntityKind::Task,deleted:true,payload:None}));
 let mut binding=Command{id:"binding".into(),kind:EntityKind::SourceBinding,deleted:false,payload:saved.entities.iter().find(|e|e.id=="binding").unwrap().versions[0].payload.clone()};
 assert!(snapshot.permits_local_edit(&binding));binding.payload.as_mut().unwrap()["entityId"]=json!("manual");
 assert!(!snapshot.permits_local_edit(&binding));
}

// 验证纪念日只被第 4 版快照接纳，并能在记录包往返中原样保留。
#[test]
fn observances_roundtrip_in_record_packages_only_in_snapshot_four(){
 let workspace=Uuid::new_v4();let device=Uuid::new_v4();
 let entity=json!({"id":"anniversary","kind":"observance","versions":[{"versionId":format!("{device}:1"),"clock":{(device.to_string()):1},"deleted":false,"payload":{"id":"anniversary","title":"纪念日","date":"2026-12-03"}}]});
 for format in [1,2,3] {assert!(serde_json::from_value::<SyncSnapshot>(json!({"format":format,"workspaceId":workspace,"entities":[entity.clone()]})).is_err());}
 let snapshot:SyncSnapshot=serde_json::from_value(json!({"format":4,"workspaceId":workspace,"entities":[entity.clone()]})).unwrap();
 let exported=format::decode_transfer(&format::encode_transfer(&snapshot).unwrap()).unwrap();
 assert_eq!(serde_json::to_value(&exported.snapshot).unwrap()["format"],4);
 assert_eq!(serde_json::to_value(&exported.snapshot).unwrap()["entities"][0],entity);
 assert!(!exported.includes_xxt_information());
}
