// SPDX-License-Identifier: AGPL-3.0-or-later
// 历史备份工作流回归：用临时数据库验证冻结快照、修订失效和本机身份保留。
// 同时约束异步恢复接口可供原生执行器调度，全部使用合成任务与独立目录。
use campus_planner_lib::{backup::format::{seal_backup,open_backup},local_store::{Identity,LocalStore,StoreError},model::{Command,EntityKind},sync::snapshot::SyncSnapshot};
use serde_json::json;
use uuid::Uuid;
use std::future::Future;
fn identity()->Identity {Identity{device_id:Uuid::new_v4().to_string(),secure_binding:Uuid::new_v4().to_string()}}
fn task(title:&str)->Command {Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":"task","title":title,"status":"todo"}))}}
#[tokio::test]
async fn frozen_same_workspace_restore_rejects_stale_and_preserves_new_edits(){
 let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&id,identity()).await.unwrap();
 let first=store.commit(task("before"),0).await.unwrap();let bytes=seal_backup(&SyncSnapshot::from_workspace(&first).unwrap(),"independent password").unwrap();
 let frozen=open_backup(&bytes,"independent password").unwrap();
 let edited=store.commit(task("after preview"),1).await.unwrap();
 assert!(matches!(store.merge_preview(&[frozen],first.workspace_revision).await,Err(StoreError::PreviewStale)));
 assert_eq!(store.load_workspace(&id).await.unwrap(),edited);
}
#[tokio::test]
async fn same_workspace_merge_retains_identity_and_backup_excludes_local_settings(){
 let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();let local=identity();let store=LocalStore::open(root.path(),&id,local.clone()).await.unwrap();
 let saved=store.commit(task("private task"),0).await.unwrap();
 let snapshot=SyncSnapshot::from_workspace(&store.load_workspace(&id).await.unwrap()).unwrap();let logical=serde_json::to_string(&snapshot).unwrap();
 assert!(!logical.contains("secret-user"));assert!(!logical.contains("secureBinding"));assert!(!logical.contains("deviceId"));assert!(!logical.contains("settings"));
 let bytes=seal_backup(&snapshot,"backup password").unwrap();let frozen=open_backup(&bytes,"backup password").unwrap();let restored=store.merge_preview(&[frozen],saved.workspace_revision).await.unwrap();
 assert_eq!(restored.device_id,local.device_id);assert_eq!(restored.entities,saved.entities);
 let before=store.load_workspace(&id).await.unwrap();assert!(open_backup(&bytes,"wrong").is_err());assert_eq!(before,store.load_workspace(&id).await.unwrap());
}
#[tokio::test]
async fn different_workspace_database_retains_old_data_and_uses_new_device_identity(){
 let root=tempfile::tempdir().unwrap();let old_id=Uuid::new_v4().to_string();let old=LocalStore::open(root.path(),&old_id,identity()).await.unwrap();let old_data=old.commit(task("keep original"),0).await.unwrap();
 let source_root=tempfile::tempdir().unwrap();let restored_id=Uuid::new_v4().to_string();let source=LocalStore::open(source_root.path(),&restored_id,identity()).await.unwrap();let original=source.commit(task("restore separately"),0).await.unwrap();
 let bytes=seal_backup(&SyncSnapshot::from_workspace(&original).unwrap(),"backup password").unwrap();let frozen=open_backup(&bytes,"backup password").unwrap();
 let fresh=identity();let restored=LocalStore::open(root.path(),&restored_id,fresh.clone()).await.unwrap();let result=restored.merge_preview(&[frozen],0).await.unwrap();
 assert_eq!(result.device_id,fresh.device_id);assert_ne!(result.device_id,original.device_id);assert_eq!(result.entities[0].versions,original.entities[0].versions);assert_eq!(old.load_workspace(&old_id).await.unwrap(),old_data);
 let next=restored.commit(task("local edit"),1).await.unwrap();assert!(next.entities[0].versions[0].version_id.starts_with(&fresh.device_id));assert_eq!(old.load_workspace(&old_id).await.unwrap(),old_data);
}


#[test]
fn opening_workspace_future_satisfies_native_send_executor_contract(){
 fn require_send(_:impl Future+Send){}
 let id=Uuid::new_v4().to_string();
 // Compile-time regression: native recovery reaches open from a Send command
 // future, unlike the original setup-only block_on call.
 require_send(LocalStore::open(std::path::PathBuf::from("unused-send-contract"),&id,identity()));
}

#[cfg(feature="desktop")]
#[test]
fn recovery_command_futures_satisfy_native_send_executor_contract(){
 fn require_send(_:impl Future+Send){}
 let _=|state:&std::sync::Arc<campus_planner_lib::runtime::AppState>|{
  require_send(state.switch(""));
  require_send(state.export());
  require_send(state.preview_backup());
  require_send(state.apply_backup(""));
 };
}
