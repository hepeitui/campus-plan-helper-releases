// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地因果版本回归：验证覆盖后仍保留并发头，并要求用户明确解决真正的内容冲突。
// 验证墓碑、计数高水位和替换失败的原子性。
use personal_campus_daily_helper::{local_store::{Identity,LocalStore,StoreError},model::{Command,EntityKind,Version},sync::snapshot::SyncSnapshot};
use serde_json::json;
use uuid::Uuid;
// 按设备计数构造一个并发版本；没有标题时表示删除标记。
fn version(device:&str,n:u64,title:Option<&str>)->Version {Version{version_id:format!("{device}:{n}"),clock:[(device.into(),n)].into(),deleted:title.is_none(),payload:title.map(|title|json!({"title":title,"status":"todo"}))}}
// 把一组并发版本装进同一任务的记录包快照。
fn snapshot(workspace:&str,versions:&[Version])->SyncSnapshot {serde_json::from_value(json!({"format":1,"workspaceId":workspace,"entities":[{"id":"task","kind":"task","versions":versions}]})).unwrap()}
// 验证显式解决操作生成覆盖三个设备时钟的新墓碑，且重开后仍保留。
#[tokio::test]
async fn explicit_resolution_preserves_all_three_clocks_and_tombstone_after_reopen() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let device=Uuid::new_v4().to_string();
    let identity=Identity{device_id:device,secure_binding:"s".repeat(32)};
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let heads=[version(&Uuid::new_v4().to_string(),1,Some("first")),version(&Uuid::new_v4().to_string(),1,None),version(&Uuid::new_v4().to_string(),1,Some("third"))];
    let merged=store.replace_preview(&snapshot(&workspace,&heads),0).await.unwrap();
    let revision=merged.entities[0].revision;let command=Command{id:"task".into(),kind:EntityKind::Task,deleted:true,payload:None};
    assert!(matches!(store.commit(command.clone(),revision).await,Err(StoreError::LocalEditConflict)));
    let resolved=store.resolve_conflict(command,revision).await.unwrap();assert_eq!(resolved.entities[0].versions.len(),1);assert!(resolved.entities[0].versions[0].deleted);
    let tombstone=&resolved.entities[0].versions[0];
    for head in heads {for (d,n) in head.clock {assert_eq!(tombstone.clock.get(&d),Some(&n));}}
    assert_eq!(tombstone.clock.get(&identity.device_id),Some(&1));
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),resolved);
}
// 验证内容相同的并发版本允许直接编辑，新版本仍继承所有相关设备的时钟。
#[tokio::test]
async fn equal_value_heads_edit_observes_all_clocks_without_conflict() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"e".repeat(32)}).await.unwrap();
    let a=version(&Uuid::new_v4().to_string(),1,Some("same"));let b=version(&Uuid::new_v4().to_string(),1,Some("same"));let merged=store.replace_preview(&snapshot(&workspace,&[a.clone(),b.clone()]),0).await.unwrap();
    let edited=store.commit(Command{id:"task".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"edited","status":"todo"}))},merged.entities[0].revision).await.unwrap();
    let heads=&edited.entities[0].versions;assert_eq!(heads.len(),1);for v in [a,b] {for (d,n) in v.clock {assert_eq!(heads[0].clock.get(&d),Some(&n));}}
}
// 验证导入快照观察到的本设备计数适用于后续写入的所有实体。
#[tokio::test]
async fn imported_highwater_is_global() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();let device=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:device.clone(),secure_binding:"g".repeat(32)}).await.unwrap();
    let incoming=version(&device,100,Some("observed"));
    store.replace_preview(&snapshot(&workspace,&[incoming]),0).await.unwrap();
    let saved=store.commit(Command{id:"different".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"next","status":"todo"}))},0).await.unwrap();
    assert_eq!(saved.entities.iter().find(|e|e.id=="different").unwrap().versions[0].version_id,format!("{device}:101"));
}

// 即使时钟用显式零分量写法伪装成不同，替换也不能保存相同因果时钟的两个头。
#[tokio::test]
async fn replacement_rejects_equivalent_clocks_and_rolls_back() {
    let root=tempfile::tempdir().unwrap();let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"e".repeat(32)}).await.unwrap();
    let saved=store.commit(Command{id:"keep".into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"Keep","status":"todo"}))},0).await.unwrap();
    let a=Uuid::new_v4().to_string();let b=Uuid::new_v4().to_string();
    let mut active=version(&a,1,Some("first"));active.clock.insert(b.clone(),1);
    let mut deleted=version(&b,1,None);deleted.clock.insert(a,1);deleted.clock.insert(Uuid::new_v4().to_string(),0);
    assert!(matches!(store.replace_preview(&snapshot(&workspace,&[active,deleted]),saved.workspace_revision).await,Err(StoreError::ProtocolCorruption)));
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
}
