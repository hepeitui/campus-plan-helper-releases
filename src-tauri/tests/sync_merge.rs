// SPDX-License-Identifier: AGPL-3.0-or-later
// 因果合并与存储集成回归：验证并发版本集合的代数性质及显式冲突解决。
// 检查墓碑防复活、全局计数高水位和版本身份不可跨实体复用，数据库使用临时目录。
use campus_planner_lib::{local_store::{Identity,LocalStore,StoreError},model::{Command,EntityKind,Version},sync::{merge::{merge_heads,conflicted},snapshot::SyncSnapshot}};
use serde_json::json;
use uuid::Uuid;
fn version(device:&str,n:u64,title:Option<&str>)->Version {Version{version_id:format!("{device}:{n}"),clock:[(device.into(),n)].into(),deleted:title.is_none(),payload:title.map(|title|json!({"title":title,"status":"todo"}))}}
fn snapshot(workspace:&str,versions:&[Version])->SyncSnapshot {serde_json::from_value(json!({"format":1,"workspaceId":workspace,"entities":[{"id":"task","kind":"task","versions":versions}]})).unwrap()}
#[test]
fn merge_is_an_antichain_and_obeys_algebra() {
    let a=Uuid::new_v4().to_string();let b=Uuid::new_v4().to_string();let c=Uuid::new_v4().to_string();
    let x=vec![version(&a,1,Some("same"))];let y=vec![version(&b,1,Some("same"))];let z=vec![version(&c,1,None)];
    let xy=merge_heads(&x,&y).unwrap();assert_eq!(xy.len(),2);assert!(!conflicted(&xy));
    assert_eq!(merge_heads(&x,&y).unwrap(),merge_heads(&y,&x).unwrap());
    assert_eq!(merge_heads(&xy,&z).unwrap(),merge_heads(&x,&merge_heads(&y,&z).unwrap()).unwrap());
    assert_eq!(merge_heads(&xy,&xy).unwrap(),xy);
    assert!(conflicted(&merge_heads(&xy,&z).unwrap()));
    let mut corrupt=x[0].clone();corrupt.payload=Some(json!({"title":"changed","status":"todo"}));assert!(merge_heads(&x,&[corrupt]).is_err());
}
#[tokio::test]
async fn explicit_resolution_dominates_three_devices_and_deleted_history_cannot_resurrect() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let device=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:device,secure_binding:"s".repeat(32)}).await.unwrap();
    let a=version(&Uuid::new_v4().to_string(),1,Some("first"));let b=version(&Uuid::new_v4().to_string(),1,None);let c=version(&Uuid::new_v4().to_string(),1,Some("third"));
    let incoming=snapshot(&workspace,&[a.clone(),b.clone(),c.clone()]);let merged=store.merge_snapshots(&[incoming.clone()]).await.unwrap();
    let revision=merged.entities[0].revision;let command=Command{id:"task".into(),kind:EntityKind::Task,deleted:true,payload:None};
    assert!(matches!(store.commit(command.clone(),revision).await,Err(StoreError::LocalEditConflict)));
    let resolved=store.resolve_conflict(command,revision).await.unwrap();assert_eq!(resolved.entities[0].versions.len(),1);assert!(resolved.entities[0].versions[0].deleted);
    let replay=store.merge_snapshots(&[incoming]).await.unwrap();assert_eq!(replay.workspace_revision,resolved.workspace_revision);assert_eq!(replay.entities,resolved.entities);
    let mut corrupt=a;corrupt.payload=Some(json!({"title":"corrupt replay","status":"todo"}));assert!(matches!(store.merge_snapshots(&[snapshot(&workspace,&[corrupt])]).await,Err(StoreError::ProtocolCorruption)));
    assert_eq!(store.load_workspace(&workspace).await.unwrap().entities,resolved.entities);
}
#[tokio::test]
async fn equal_value_heads_edit_observes_all_clocks_without_conflict() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"e".repeat(32)}).await.unwrap();
    let a=version(&Uuid::new_v4().to_string(),1,Some("same"));let b=version(&Uuid::new_v4().to_string(),1,Some("same"));let merged=store.merge_snapshots(&[snapshot(&workspace,&[a.clone(),b.clone()])]).await.unwrap();
    let edited=store.commit(Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"edited","status":"todo"}))},merged.entities[0].revision).await.unwrap();
    let heads=&edited.entities[0].versions;assert_eq!(heads.len(),1);for v in [a,b] {for (d,n) in v.clock {assert_eq!(heads[0].clock.get(&d),Some(&n));}}
}
#[tokio::test]
async fn incoming_highwater_is_global_and_version_ids_cannot_move_between_entities() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let device=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:device.clone(),secure_binding:"g".repeat(32)}).await.unwrap();
    let incoming=version(&device,100,Some("observed"));
    store.merge_snapshots(&[snapshot(&workspace,&[incoming.clone()])]).await.unwrap();
    let saved=store.commit(Command{id:"different".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"next","status":"todo"}))},0).await.unwrap();
    assert_eq!(saved.entities.iter().find(|e|e.id=="different").unwrap().versions[0].version_id,format!("{device}:101"));
    let moved:SyncSnapshot=serde_json::from_value(json!({"format":1,"workspaceId":workspace,"entities":[{"id":"moved","kind":"task","versions":[incoming]}]})).unwrap();
    assert!(matches!(store.merge_snapshots(&[moved]).await,Err(StoreError::ProtocolCorruption)));
}
