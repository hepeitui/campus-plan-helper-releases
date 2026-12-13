// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地优先存储回归：通过临时数据库验证重启持久化、乐观修订、冻结导入和模式迁移。
// 覆盖课程关系、任务重复、日程与纪念日校验，失败输入不得修改已保存业务状态。
use personal_campus_daily_helper::{local_store::{Identity, LocalStore, StoreError}, model::{Command, EntityKind, ImportDraft}};
use serde_json::json;
use uuid::Uuid;

// 生成可供临时本地数据库首次打开和重开的测试设备身份。
fn identity()->Identity { Identity {device_id:Uuid::new_v4().to_string(),secure_binding:Uuid::new_v4().to_string()} }
// 用指定编号和标题构造带固定截止时间的待办写入命令。
fn task(id:&str,title:&str)->Command { Command {id:id.into(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"id":id,"title":title,"status":"todo","due":"2026-11-21T10:00:00+08:00"}))} }
// 为指定工作区和预览代次组装一批模拟 CSV 导入命令。
fn draft(workspace:&str,commands:Vec<Command>,generation:&str)->ImportDraft {
    ImportDraft {workspace_id:workspace.into(),generation:generation.into(),fingerprint:"file:local.csv".into(),commands}
}
// 验证离线编辑重开后仍保存，且基于旧修订的编辑会被拒绝。
#[tokio::test]
async fn offline_edits_survive_restart_and_preserve_optimistic_drafts() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let identity=identity();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let initial=store.load_workspace(&workspace).await.unwrap();
    assert!(!initial.settings.xxt_enabled);
    let created=store.commit(task("lab","CS144 Lab1"),0).await.unwrap();
    let edited=store.commit(task("lab","CS144 Lab1 revised"),1).await.unwrap();
    assert!(matches!(store.commit(task("lab","outdated draft"),1).await,Err(StoreError::LocalEditConflict)));
    assert_eq!(edited.entities[0].versions[0].payload.as_ref().unwrap()["title"],"CS144 Lab1 revised");
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),edited);
    let second=store.commit(task("exam","Prepare exam"),0).await.unwrap();
    assert_ne!(second.entities[0].versions[0].version_id,created.entities[0].versions[0].version_id);
    let mut completed=task("lab","CS144 Lab1 revised"); completed.payload.as_mut().unwrap()["status"]=json!("done");
    let done=store.commit(completed,2).await.unwrap();
    assert_eq!(done.entities.iter().find(|e|e.id=="lab").unwrap().versions[0].payload.as_ref().unwrap()["status"],"done");
}
// 验证带可选时间边界的任务能原样重开，非法日期或时间不会改变已保存数据。
#[tokio::test]
async fn schedules_preserve_optional_boundaries_and_reject_invalid_dates_without_mutation() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let identity=identity();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    // 把旧事件样例转为任务载荷，以同一格式提交数据和比较重开结果。
    let canonical=|mut payload:serde_json::Value| {
        let object=payload.as_object_mut().unwrap();
        if let Some(end)=object.remove("end") {object.insert("due".into(),end);}
        object.insert("status".into(),json!("todo"));
        payload
    };
    let payloads=[
        json!({"title":"All-day conference","date":"2026-11-21","reminders":[{"minutesBefore":30}]}),
        json!({"title":"Office opens","date":null,"start":"2026-11-22T09:00:00+08:00","end":null}),
        json!({"title":"Submission closes","date":"2026-11-23","end":"2026-11-23T18:00:00+08:00"}),
        json!({"title":"Explicit all-day","date":"2026-11-24","start":null,"end":null}),
        json!({"title":"Timed without date","start":"2026-11-25T10:00:00+08:00","end":"2026-11-25T03:00:00Z"}),
    ];
    for (index,payload) in payloads.iter().enumerate() {
        store.commit(Command {id:format!("event-{index}"),kind:EntityKind::Task,deleted:false,payload:Some(canonical(payload.clone()))},0).await.unwrap();
    }
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let saved=store.load_workspace(&workspace).await.unwrap();
    for (index,payload) in payloads.iter().enumerate() {
        let id=format!("event-{index}");
        let entity=saved.entities.iter().find(|entity|entity.id==id).unwrap();
        assert_eq!(entity.versions[0].payload.as_ref().unwrap(),&canonical(payload.clone()));
    }
    let invalid_payloads=[
        json!({"title":"Inverted instants","start":"2026-11-25T10:00:00+08:00","end":"2026-11-25T01:00:00Z"}),
        json!({"title":"Impossible date","date":"2026-02-30"}),
        json!({"title":"Bad optional date","date":"2026-02-30","start":"2026-11-25T10:00:00+08:00"}),
        json!({"title":"Bad start","date":"2026-11-25","start":"10:00"}),
        json!({"title":"Bad end","end":17}),
        json!({"title":"Credentials rejected","date":"2026-11-25","accessToken":"secret"}),
    ];
    for payload in invalid_payloads {
        assert!(matches!(store.commit(Command {id:"event-0".into(),kind:EntityKind::Task,deleted:false,payload:Some(canonical(payload))},1).await,Err(StoreError::InvalidPayload)));
        assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
    }
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
}

// 验证旧事件的明文包迁移保留载荷和墓碑，并按当前格式重导出。
#[tokio::test]
async fn legacy_plaintext_events_restore_as_tasks_with_tombstones() {
    use personal_campus_daily_helper::{backup::{format,restore},sync::snapshot::SyncSnapshot};
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,identity()).await.unwrap();
    let device=Uuid::new_v4().to_string();
    let bytes=serde_json::to_vec(&json!({"format":1,"snapshot":{"format":1,"workspaceId":workspace,"entities":[
        {"id":"old","kind":"event","versions":[{"versionId":format!("{device}:1"),"clock":{(device.clone()):1},"deleted":false,
            "payload":{"title":"旧日程","end":"2026-01-31T11:30:00+08:00","location":"旧地点","eventType":"exam","notes":"原备注","reminders":[{"minutesBefore":30}]}}]},
        {"id":"removed","kind":"event","versions":[{"versionId":format!("{device}:2"),"clock":{(device.clone()):2},"deleted":true,"payload":null}]}
    ]}})).unwrap();
    let restored=restore::apply(&store,format::decode_transfer(&bytes).unwrap(),0).await.unwrap();
    let old=restored.entities.iter().find(|e|e.id=="old").unwrap();
    assert_eq!(old.kind,EntityKind::Task);
    let payload=old.versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["due"],"2026-01-31T11:30:00+08:00");
    assert_eq!(payload["legacyEventType"],"exam");
    assert_eq!(payload["notes"],"原备注");
    let removed=restored.entities.iter().find(|e|e.id=="removed").unwrap();
    assert_eq!(removed.kind,EntityKind::Task);
    assert!(removed.versions[0].deleted);
    assert_eq!(removed.versions[0].clock[&device],2);
    let exported=format::encode_transfer(&SyncSnapshot::from_workspace(&restored).unwrap()).unwrap();
    let reopened=format::decode_transfer(&exported).unwrap();
    assert_eq!(serde_json::to_value(&reopened.snapshot).unwrap()["format"],4);
    assert_eq!(reopened.snapshot.entities().iter().find(|e|e.id=="removed").unwrap().versions,removed.versions);
}

// 验证 SQLite 第 3 版迁移保留设备身份、并发版本和旧版本指纹。
#[tokio::test]
async fn sqlite_v3_migration_preserves_conflict_heads_identity_and_history() {
    use sqlx::{Connection,Row};
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let identity=identity();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    store.close().await;
    let path=root.path().join("workspaces").join(&workspace).join("planner.sqlite3");
    let options=sqlx::sqlite::SqliteConnectOptions::new().filename(path);
    let mut db=sqlx::SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::query("INSERT INTO entities VALUES('old','\"event\"',7)").execute(&mut db).await.unwrap();
    for (device,deleted) in [(Uuid::new_v4(),false),(Uuid::new_v4(),true)] {
        sqlx::query("INSERT INTO entity_versions VALUES(?,?,?,?,?)")
            .bind(format!("{device}:1")).bind("old").bind(json!({(device.to_string()):1}).to_string()).bind(deleted)
            .bind(if deleted {None} else {Some(json!({"title":"冲突日程","date":"2026-02-01","location":"A","eventType":"personal"}).to_string())})
            .execute(&mut db).await.unwrap();
    }
    sqlx::query("ALTER TABLE metadata ADD COLUMN dirty INTEGER NOT NULL DEFAULT 0").execute(&mut db).await.unwrap();
    sqlx::query("PRAGMA user_version=3").execute(&mut db).await.unwrap();
    db.close().await.unwrap();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let migrated=store.load_workspace(&workspace).await.unwrap();
    assert_eq!(migrated.device_id,identity.device_id);
    assert_eq!(migrated.entities[0].kind,EntityKind::Task);
    assert_eq!(migrated.entities[0].revision,8);
    assert_eq!(migrated.entities[0].versions.len(),2);
    assert!(personal_campus_daily_helper::sync::merge::conflicted(&migrated.entities[0].versions));
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),migrated);
    store.close().await;
    let mut db=sqlx::SqliteConnection::connect_with(&options).await.unwrap();
    let row=sqlx::query("SELECT COUNT(*) AS n FROM version_fingerprints WHERE kind='\"event\"'").fetch_one(&mut db).await.unwrap();
    assert_eq!(row.get::<i64,_>("n"),2);
}

// 验证重复任务必须有有效日期锚点、合法间隔和正确的单次完成状态。
#[tokio::test]
async fn task_recurrence_validates_anchors_bounds_and_occurrence_states() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,identity()).await.unwrap();
    let valid=json!({"title":"月底","status":"todo","date":"2026-01-31","location":"A","recurrence":{"unit":"month","interval":1,"until":"2026-03-31"},"occurrenceStatuses":{"2026-01-31":"done"}});
    store.commit(Command{id:"monthly".into(),kind:EntityKind::Task,deleted:false,payload:Some(valid.clone())},0).await.unwrap();
    for invalid in [
        json!({"title":"No anchor","status":"todo","recurrence":{"unit":"day","interval":1}}),
        json!({"title":"Zero","status":"todo","date":"2026-01-31","recurrence":{"unit":"week","interval":0}}),
        json!({"title":"Too large","status":"todo","date":"2026-01-31","recurrence":{"unit":"week","interval":1001}}),
        json!({"title":"Earlier","status":"todo","date":"2026-01-31","recurrence":{"unit":"month","interval":1,"until":"2026-01-30"}}),
        json!({"title":"Bad state","status":"todo","occurrenceStatuses":{"2026-01-31":"completed"}}),
        json!({"title":"Bad key","status":"todo","occurrenceStatuses":{"2026-02-30":"done"}})
    ] {
        assert!(matches!(store.commit(Command{id:"invalid".into(),kind:EntityKind::Task,deleted:false,payload:Some(invalid)},0).await,Err(StoreError::InvalidPayload)));
    }
    assert!(matches!(store.commit(Command{id:"legacy".into(),kind:EntityKind::Event,deleted:true,payload:None},0).await,Err(StoreError::InvalidPayload)));
}

// 验证导入预览只可应用一次，后续编辑或改选会使它失效，非法批次则不会留下部分记录。
#[tokio::test]
async fn previews_are_immutable_transactional_and_invalidated_by_edits_or_selection() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,identity()).await.unwrap();
    let preview=store.preview_import(draft(&workspace,vec![task("lab","Original file")],"first")).await.unwrap();
    store.commit(task("other","Local edit"),0).await.unwrap();
    assert!(matches!(store.apply_import(&preview.preview_id).await,Err(StoreError::PreviewStale)));
    let first=store.preview_import(draft(&workspace,vec![task("lab","Old selection")],"second")).await.unwrap();
    let second=store.preview_import(draft(&workspace,vec![task("lab","Selected file")],"third")).await.unwrap();
    assert!(matches!(store.apply_import(&first.preview_id).await,Err(StoreError::PreviewStale)));
    let applied=store.apply_import(&second.preview_id).await.unwrap();
    assert_eq!(applied.entities.iter().find(|e|e.id=="lab").unwrap().versions[0].payload.as_ref().unwrap()["title"],"Selected file");
    assert!(matches!(store.apply_import(&second.preview_id).await,Err(StoreError::PreviewStale)));
    let repeat=store.preview_import(draft(&workspace,vec![task("lab","Selected file")],"fourth")).await.unwrap();
    assert_eq!((repeat.added,repeat.updated,repeat.deleted),(0,0,0));
    assert_eq!(store.apply_import(&repeat.preview_id).await.unwrap(),applied);
    let mut invalid=task("invalid","Bad status"); invalid.payload.as_mut().unwrap()["status"]=json!("unknown");
    assert!(matches!(store.preview_import(draft(&workspace,vec![task("new","Must not be saved"),invalid],"fifth")).await,Err(StoreError::InvalidPayload)));
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),applied);
}
// 验证设备安全绑定不符时不能打开旧身份，新安装能保留业务数据但以独立设备写入。
#[tokio::test]
async fn secure_identity_is_required_and_a_new_install_never_clones_the_old_writer() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let old=identity();
    let store=LocalStore::open(root.path(),&workspace,old.clone()).await.unwrap();
    let before=store.commit(task("lab","Keep content"),0).await.unwrap(); store.close().await;
    let bad=Identity {device_id:old.device_id.clone(),secure_binding:"different-secret-which-is-at-least-32-bytes".into()};
    assert!(matches!(LocalStore::open(root.path(),&workspace,bad).await,Err(StoreError::IdentityUnavailable)));
    let new=identity(); let store=LocalStore::open(root.path(),&workspace,new.clone()).await.unwrap();
    let restored=store.load_workspace(&workspace).await.unwrap();
    assert_eq!(restored.entities,before.entities); assert_eq!(restored.device_id,new.device_id);
    let edited=store.commit(task("lab","New writer"),1).await.unwrap();
    let version=&edited.entities[0].versions[0];
    assert!(version.clock.contains_key(&old.device_id)); assert!(version.clock.contains_key(&new.device_id));
}

// 验证课程按有效学期的周数和节次校验，缺失或删除学期不应连带移除课程。
#[tokio::test]
async fn courses_validate_against_the_effective_semester_and_keep_orphans() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let writer=identity();
    let store=LocalStore::open(root.path(),&workspace,writer.clone()).await.unwrap();
    let semester=Command {id:"term".into(),kind:EntityKind::Semester,deleted:false,payload:Some(json!({
        "name":"Autumn","timezone":"Asia/Shanghai","week1Monday":"2026-09-07","weekCount":16,
        "sections":[{"section":1,"start":"08:00","end":"08:45"},{"section":2,"start":"08:55","end":"09:40"}]
    }))};
    let course=Command {id:"course".into(),kind:EntityKind::Course,deleted:false,payload:Some(json!({
        "title":"Physics","semesterId":"term","sourceId":"file","source":"file",
        "weekday":1,"startSection":1,"endSection":2,"weeks":[1,16],
        "importDetails":"教授甲 / 教授乙\n东校区 实验楼-401（分组实验）","notes":"保留我的个人备注"
    }))};
    let mut invalid=course.clone(); invalid.payload.as_mut().unwrap()["endSection"]=json!(3);
    assert!(matches!(store.preview_import(draft(&workspace,vec![invalid,semester.clone()],"invalid-section")).await,Err(StoreError::InvalidPayload)));
    assert!(store.load_workspace(&workspace).await.unwrap().entities.is_empty());
    let mut invalid=course.clone(); invalid.payload.as_mut().unwrap()["weeks"]=json!([17]);
    assert!(matches!(store.preview_import(draft(&workspace,vec![semester.clone(),invalid],"invalid-week")).await,Err(StoreError::InvalidPayload)));
    let preview=store.preview_import(draft(&workspace,vec![course.clone(),semester],"valid")).await.unwrap();
    let applied=store.apply_import(&preview.preview_id).await.unwrap();
    assert_eq!(applied.entities.len(),2);
    let saved=applied.entities.iter().find(|entity|entity.id=="course").unwrap().versions[0].payload.as_ref().unwrap();
    assert_eq!(saved["importDetails"],"教授甲 / 教授乙\n东校区 实验楼-401（分组实验）");
    assert_eq!(saved["notes"],"保留我的个人备注");
    let mut invalid=course.clone();invalid.payload.as_mut().unwrap()["importDetails"]=json!({"teacher":"not plain text"});
    assert!(matches!(store.preview_import(draft(&workspace,vec![invalid],"invalid-details")).await,Err(StoreError::InvalidPayload)));
    let deleted=Command {id:"term".into(),kind:EntityKind::Semester,deleted:true,payload:None};
    let orphaned=store.commit(deleted,1).await.unwrap();
    assert!(!orphaned.entities.iter().find(|e|e.id=="course").unwrap().versions[0].deleted);
    let mut orphan=course; orphan.id="missing-parent-course".into();
    orphan.payload.as_mut().unwrap()["semesterId"]=json!("missing");
    let preview=store.preview_import(draft(&workspace,vec![orphan],"orphan")).await.unwrap();
    assert_eq!(store.apply_import(&preview.preview_id).await.unwrap().entities.len(),3);
    let final_state=store.load_workspace(&workspace).await.unwrap();
    store.close().await;
    let reopened=LocalStore::open(root.path(),&workspace,writer).await.unwrap();
    assert_eq!(reopened.load_workspace(&workspace).await.unwrap(),final_state);
}

// 验证课程补课或调课记录即使缺少原课程，也必须使用真实日期和递增的起止时间。
#[tokio::test]
async fn course_exceptions_require_real_dates_and_increasing_times_without_a_parent() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,identity()).await.unwrap();
    let exception=Command {id:"extra".into(),kind:EntityKind::CourseException,deleted:false,payload:Some(json!({
        "courseId":"missing","originalDate":"2026-11-20","kind":"extra",
        "date":"2026-11-21","start":"09:00","end":"10:00"
    }))};
    for (key,value) in [("originalDate","2026-02-30"),("date","2026-02-30"),("start","25:00"),("end","09:00")] {
        let mut invalid=exception.clone(); invalid.payload.as_mut().unwrap()[key]=json!(value);
        assert!(matches!(store.commit(invalid,0).await,Err(StoreError::InvalidPayload)));
    }
    let mut moved=exception.clone(); moved.payload.as_mut().unwrap()["kind"]=json!("move");
    moved.payload.as_mut().unwrap()["end"]=json!("08:00");
    assert!(matches!(store.commit(moved,0).await,Err(StoreError::InvalidPayload)));
    let saved=store.commit(exception,0).await.unwrap();
    assert_eq!(saved.entities.len(),1);
}

// 把给定载荷包装成独立日程写入命令，便于测试同一日程的校验规则。
fn schedule(payload:serde_json::Value)->Command {
    Command {id:"personal-schedule".into(),kind:EntityKind::Schedule,deleted:false,payload:Some(payload)}
}

// 验证独立日程只接受合法时间、提醒和规定字段，拒绝编辑时保留上次保存结果。
#[tokio::test]
async fn personal_schedule_validates_closed_payload_without_mutating_on_failure() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string();
    let store=LocalStore::open(root.path(),&workspace,identity()).await.unwrap();
    let valid=json!({"id":"personal-schedule","title":"Meeting","start":"2026-12-01T23:30:00+08:00","end":"2026-12-01T16:30:00Z","location":null,"notes":"Private","reminders":[{"minutesBefore":1},{"minutesBefore":525600}]});
    let saved=store.commit(schedule(valid.clone()),0).await.unwrap();
    let mut invalid=Vec::new();
    for key in ["start","end"] {
        let mut value=valid.clone(); value.as_object_mut().unwrap().remove(key); invalid.push(value);
        for boundary in [json!(null),json!(""),json!("2026-12-01T23:30:00"),json!("2026-02-30T23:30:00+08:00")] {
            let mut value=valid.clone(); value[key]=boundary; invalid.push(value);
        }
    }
    for end in ["2026-12-01T15:30:00Z","2026-12-01T15:29:59Z"] {
        let mut value=valid.clone(); value["end"]=json!(end); invalid.push(value);
    }
    for key in ["status","due","date","recurrence","sourceId","projectId","allDay","unknown"] {
        let mut value=valid.clone(); value[key]=json!(null); invalid.push(value);
    }
    for minutes in [json!(0),json!(-1),json!(525601),json!(1.5),json!("10"),json!(true),json!(null)] {
        let mut value=valid.clone(); value["reminders"]=json!([{"minutesBefore":minutes}]); invalid.push(value);
    }
    for rules in [json!(null),json!({}),json!([{}]),json!([{"minutesBefore":10,"extra":true}])] {
        let mut value=valid.clone(); value["reminders"]=rules; invalid.push(value);
    }
    for (key,bad) in [("title",json!("  ")),("notes",json!(1)),("location",json!(false)),("id",json!("different"))] {
        let mut value=valid.clone(); value[key]=bad; invalid.push(value);
    }
    for value in invalid {
        assert!(matches!(store.commit(schedule(value.clone()),1).await,Err(StoreError::InvalidPayload)),"accepted {value}");
        assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
    }
    let mut empty=valid.clone(); empty["reminders"]=json!([]);
    store.commit(schedule(empty),1).await.unwrap();
    let mut absent=valid; absent.as_object_mut().unwrap().remove("reminders");
    store.commit(schedule(absent),2).await.unwrap();
    let mut old_task=task("zero-task","Zero still allowed");
    old_task.payload.as_mut().unwrap()["reminders"]=json!([{"minutesBefore":0}]);
    store.commit(old_task,0).await.unwrap();
}

// 验证旧版数据库升级后保留任务和身份，支持日程重开，并拒绝高于当前版本的库。
#[tokio::test]
async fn schema_v7_gate_preserves_v4_tasks_identity_and_schedule_on_reopen() {
    use sqlx::Connection;
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let identity=identity();
    let path=root.path().join("workspaces").join(&workspace).join("planner.sqlite3");
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let before=store.commit(task("existing-task","Keep task"),0).await.unwrap();
    store.close().await;
    let mut db=sqlx::SqliteConnection::connect_with(&sqlx::sqlite::SqliteConnectOptions::new().filename(&path)).await.unwrap();
    sqlx::query("ALTER TABLE metadata ADD COLUMN dirty INTEGER NOT NULL DEFAULT 0").execute(&mut db).await.unwrap();
    sqlx::query("PRAGMA user_version=4").execute(&mut db).await.unwrap();
    db.close().await.unwrap();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),before);
    let saved=store.commit(schedule(json!({"title":"Schedule","start":"2026-12-01T14:00:00+08:00","end":"2026-12-01T15:30:00+08:00","reminders":[{"minutesBefore":10}]})),0).await.unwrap();
    assert_eq!(saved.entities.iter().find(|entity|entity.id=="personal-schedule").unwrap().kind,EntityKind::Schedule);
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
    store.close().await;
    let mut db=sqlx::SqliteConnection::connect_with(&sqlx::sqlite::SqliteConnectOptions::new().filename(&path)).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("PRAGMA user_version").fetch_one(&mut db).await.unwrap(),7);
    sqlx::query("PRAGMA user_version=8").execute(&mut db).await.unwrap();
    db.close().await.unwrap();
    assert!(matches!(LocalStore::open(root.path(),&workspace,identity).await,Err(StoreError::InvalidPayload)));
}

// 验证第 6 版云端配置和缓存被清除，失败的升级不会写入部分变更。
#[tokio::test]
async fn schema_v7_retires_cloud_state_without_changing_local_workspace() {
    use sqlx::{Connection,Executor};
    let root=tempfile::tempdir().unwrap();
    let workspace=Uuid::new_v4().to_string();
    let identity=identity();
    let options=sqlx::sqlite::SqliteConnectOptions::new().filename(root.path().join("workspaces").join(&workspace).join("planner.sqlite3"));
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    store.commit(task("local","Keep task"),0).await.unwrap();
    store.commit(task("removed","Deleted task"),0).await.unwrap();
    let mut expected=store.commit(Command{id:"removed".into(),kind:EntityKind::Task,deleted:true,payload:None},1).await.unwrap();
    expected.settings.xxt_enabled=true;
    store.close().await;

    let mut db=sqlx::SqliteConnection::connect_with(&options).await.unwrap();
    db.execute(r#"
        ALTER TABLE metadata ADD COLUMN dirty INTEGER NOT NULL DEFAULT 1;
        ALTER TABLE integration_settings ADD COLUMN cloud_enabled INTEGER NOT NULL DEFAULT 1 CHECK(cloud_enabled IN(0,1));
        ALTER TABLE integration_settings ADD COLUMN generation INTEGER NOT NULL DEFAULT 3;
        ALTER TABLE integration_settings ADD COLUMN target TEXT;
        ALTER TABLE integration_settings ADD COLUMN status TEXT NOT NULL DEFAULT '"off"';
        ALTER TABLE integration_settings ADD COLUMN pending_uploads INTEGER NOT NULL DEFAULT 1;
        ALTER TABLE integration_settings ADD COLUMN downloaded INTEGER NOT NULL DEFAULT 2;
        ALTER TABLE integration_settings ADD COLUMN conflicts INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE integration_settings ADD COLUMN last_success_at TEXT;
        UPDATE integration_settings SET xxt_enabled=1,target='synthetic target';
        UPDATE metadata SET sequence=100;
        CREATE TABLE pending_uploads(id TEXT PRIMARY KEY,binding_generation INTEGER NOT NULL,workspace_revision INTEGER NOT NULL,bytes BLOB NOT NULL);
        INSERT INTO pending_uploads VALUES('test',3,3,X'01');
        CREATE TABLE remote_cache(path TEXT PRIMARY KEY,etag TEXT);
        INSERT INTO remote_cache VALUES('test','test');
        CREATE TABLE sync_header(singleton INTEGER PRIMARY KEY CHECK(singleton=1),generation INTEGER NOT NULL,bytes BLOB NOT NULL);
        INSERT INTO sync_header VALUES(1,3,X'01');
        CREATE TABLE sync_failure(singleton INTEGER PRIMARY KEY CHECK(singleton=1),category TEXT NOT NULL);
        INSERT INTO sync_failure VALUES(1,'synthetic failure');
        PRAGMA user_version=6;
    "#).await.unwrap();
    db.close().await.unwrap();

    let bad_identity=Identity {device_id:identity.device_id.clone(),secure_binding:"wrong-binding".repeat(3)};
    assert!(matches!(LocalStore::open(root.path(),&workspace,bad_identity).await,Err(StoreError::IdentityUnavailable)));
    let mut db=sqlx::SqliteConnection::connect_with(&options).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("PRAGMA user_version").fetch_one(&mut db).await.unwrap(),6);
    assert_eq!(sqlx::query_scalar::<_,String>("SELECT target FROM integration_settings").fetch_one(&mut db).await.unwrap(),"synthetic target");
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM pending_uploads").fetch_one(&mut db).await.unwrap(),1);
    db.close().await.unwrap();

    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),expected);
    store.close().await;
    let mut db=sqlx::SqliteConnection::connect_with(&options).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("PRAGMA user_version").fetch_one(&mut db).await.unwrap(),7);
    let obsolete=sqlx::query_scalar::<_,String>("SELECT name FROM sqlite_schema WHERE name IN ('pending_uploads','remote_cache','sync_header','sync_failure','integration_settings_old')").fetch_all(&mut db).await.unwrap();
    assert!(obsolete.is_empty(),"{obsolete:?}");
    let columns=sqlx::query_scalar::<_,String>("SELECT name FROM pragma_table_info('integration_settings') ORDER BY cid").fetch_all(&mut db).await.unwrap();
    assert_eq!(columns,["singleton","xxt_enabled"]);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM pragma_table_info('metadata') WHERE name='dirty'").fetch_one(&mut db).await.unwrap(),0);
    db.close().await.unwrap();

    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),expected);
    let edited=store.commit(task("local","Next edit"),1).await.unwrap();
    assert_eq!(edited.entities.iter().find(|e|e.id=="local").unwrap().versions[0].version_id,format!("{}:101",identity.device_id));
    let snapshot=personal_campus_daily_helper::sync::snapshot::SyncSnapshot::from_workspace(&edited).unwrap();
    let replaced=store.replace_preview(&snapshot,edited.workspace_revision).await.unwrap();
    assert!(!replaced.settings.xxt_enabled);
}

// 验证闰日纪念日可以写入、重开和删除，无效日期或任务式字段不会改变记录。
#[tokio::test]
async fn observance_roundtrip_rejects_time_status_and_invalid_dates() {
    let root=tempfile::tempdir().unwrap(); let workspace=Uuid::new_v4().to_string(); let identity=identity();
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    let command=Command{id:"anniversary".into(),kind:EntityKind::Observance,deleted:false,payload:Some(json!({"title":"纪念日","date":"2028-02-29"}))};
    let saved=store.commit(command.clone(),0).await.unwrap();
    for payload in [json!({"title":"bad","date":"2026-02-29"}),json!({"title":"bad","date":"2028-02-29","start":"00:00"}),json!({"title":"bad","date":"2028-02-29","status":"todo"}),json!({"title":"bad","date":"2028-02-29","reminders":[]})] {
        assert!(matches!(store.commit(Command{payload:Some(payload),..command.clone()},1).await,Err(StoreError::InvalidPayload)));
        assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
    }
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity.clone()).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),saved);
    let deleted=store.commit(Command{deleted:true,payload:None,..command},1).await.unwrap();
    store.close().await;
    let store=LocalStore::open(root.path(),&workspace,identity).await.unwrap();
    assert_eq!(store.load_workspace(&workspace).await.unwrap(),deleted);
}
