// SPDX-License-Identifier: AGPL-3.0-or-later
// 来源缺失对账回归：用合成账号快照与内存命令应用检查完整分类的消失处理。
// 覆盖无日期旧记录、非法来源、冲突和墓碑保护，并验证保存后提醒同步失效。
use super::*;
use crate::{model::{ImportDraft, Settings, Version}, xxt_client::XxtRecord, xxt_sync::map_records};
use serde_json::json;

// 创建没有实体或同步设置的内存测试工作区。
fn empty() -> Workspace {
    Workspace { workspace_id: "test".into(), workspace_revision: 0, device_id: "device".into(), entities: vec![], settings: Settings { xxt_enabled: false } }
}
// 构造同一账号下作业、考试和通知各一条的合成快照。
fn snapshot() -> XxtSnapshot {
    XxtSnapshot { account_key: "account-one".into(), account_label: "Student".into(), records: ["assignments", "exams", "notices"].into_iter().map(|category| XxtRecord {
        id: "course:item:7".into(), category: category.into(), title: "Remote title".into(), notes: "Remote notes".into(),
        start: None, due: Some("2099-12-01T12:00:00+08:00".into()), date: None, due_estimate: None,
        url: "https://mooc1.chaoxing.com/work".into(), completed: false, source_completed: Some(false), source_closed: false,
    }).collect() }
}
// 列出测试中可以标记为完整读取的三个分类。
fn scopes() -> Vec<String> { vec!["assignments".into(), "exams".into(), "notices".into()] }
// 将导入命令应用到测试工作区内存，替换对应实体版本或插入新实体。
fn apply_memory(workspace: &mut Workspace, commands: Vec<Command>) {
    for command in commands {
        let version = Version { version_id: "version".into(), clock: Default::default(), deleted: command.deleted, payload: command.payload };
        if let Some(entity) = workspace.entities.iter_mut().find(|entity| entity.id == command.id) { entity.versions = vec![version]; }
        else { workspace.entities.push(Entity { id: command.id, kind: command.kind, revision: 1, versions: vec![version] }); }
    }
}
// 将给定快照映射并导入空工作区，为缺失对账准备已有绑定和任务。
fn seeded(remote: &XxtSnapshot) -> Workspace {
    let mut workspace = empty();
    let commands = map_records(&workspace, remote);
    apply_memory(&mut workspace, commands);
    workspace
}

// 验证完整空快照只将任务标为完成并记录来源缺失，保留本地编辑，且记录回归也不会重新打开任务。
#[test]
fn complete_empty_read_retires_all_categories_preserving_local_data_and_baseline() {
    let mut remote = snapshot();
    let mut workspace = seeded(&remote);
    for task in workspace.entities.iter_mut().filter(|entity| entity.kind == EntityKind::Task) {
        let value = task.versions[0].payload.as_mut().unwrap();
        value["title"] = json!("My title"); value["notes"] = json!("My notes");
        value["due"] = json!("2099-12-02T12:00:00+08:00"); value["date"] = json!("2099-12-02");
        value["reminders"] = json!([{"minutesBefore":60}]); value["status"] = json!("in_progress");
    }
    let before = workspace.clone();
    remote.records.clear();
    let mut commands = vec![];
    assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut commands), 3);
    assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut commands), 0);
    for command in &commands {
        let original = before.entities.iter().find(|entity| entity.id == command.id).unwrap().versions[0].payload.as_ref().unwrap();
        let mut expected = original.clone(); expected["status"] = json!("done");
        let mut baseline: Value = serde_json::from_str(original["sourceStatus"].as_str().unwrap()).unwrap();
        assert_eq!(baseline["sourceCompleted"], false);
        baseline["sourceMissing"] = json!(true); expected["sourceStatus"] = json!(baseline.to_string());
        assert_eq!(command.payload.as_ref(), Some(&expected)); assert!(!command.deleted);
    }
    apply_memory(&mut workspace, commands);
    assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut vec![]), 0);
    assert_eq!(workspace.entities.iter().filter(|entity| entity.kind == EntityKind::SourceBinding).collect::<Vec<_>>(), before.entities.iter().filter(|entity| entity.kind == EntityKind::SourceBinding).collect::<Vec<_>>());
    // 平台记录再次出现但仍未提交时，不能把本地已完成的任务改回待办。
    let returning = map_records(&workspace, &snapshot());
    for command in &returning { if command.kind == EntityKind::Task { assert_eq!(command.payload.as_ref().unwrap()["status"], "done"); } }
    apply_memory(&mut workspace, returning);
    assert!(workspace.entities.iter().filter(|entity| entity.kind == EntityKind::Task).all(|entity| entity.versions[0].payload.as_ref().unwrap()["status"] == "done"));
}

// 验证原始快照中的旧记录或无日期记录仍算存在，缺失对账只处理同账号的明确指定分类。
#[test]
fn raw_old_and_undated_records_are_present_and_categories_are_explicit() {
    let mut remote = snapshot(); let workspace = seeded(&remote);
    remote.records[0].due = Some("2000-01-01T00:00:00Z".into());
    remote.records[1].due = None; remote.records[2].due = None;
    assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut vec![]), 0);
    remote.records.clear();
    assert_eq!(reconcile_missing(&workspace, &remote, &[], &mut vec![]), 0);
    assert_eq!(reconcile_missing(&workspace, &remote, &["unsupported".into()], &mut vec![]), 0);
    let mut commands = vec![];
    assert_eq!(reconcile_missing(&workspace, &remote, &["exams".into()], &mut commands), 1);
    let task = commands[0].payload.as_ref().unwrap();
    let binding = workspace.entities.iter().find(|entity| Some(entity.id.as_str()) == task["sourceId"].as_str()).unwrap();
    assert_eq!(binding.versions[0].payload.as_ref().unwrap()["businessKey"], "exams:course:item:7");
    remote.account_key = "foreign-account".into();
    assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut vec![]), 0);
}

// 验证来源无法确认、数据无效、版本冲突或已经删除时，不生成任务变更。
#[test]
fn invalid_provenance_conflicts_tombstones_and_manual_tasks_are_untouched() {
    let mut remote = snapshot(); remote.records.truncate(1);
    let seed = seeded(&remote); remote.records.clear();
    let task_index = seed.entities.iter().position(|entity| entity.kind == EntityKind::Task).unwrap();
    let binding_index = seed.entities.iter().position(|entity| entity.kind == EntityKind::SourceBinding).unwrap();
    for case in 0..22 {
        let mut workspace = seed.clone();
        match case {
            0 => workspace.entities[task_index].versions[0].payload.as_mut().unwrap().as_object_mut().unwrap().remove("sourceId").map(|_| ()).unwrap(),
            1 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["issuerOrigin"] = json!("https://evil.example"),
            2 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["platform"] = json!("manual"),
            3 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["accountKey"] = json!("foreign"),
            4 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["entityId"] = json!("another-task"),
            5 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["entityKind"] = json!("schedule"),
            6 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["businessKey"] = json!("assignments:other"),
            7 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["businessKey"] = json!("assignments:"),
            8 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["businessKey"] = json!("unknown:7"),
            9 => { let v = workspace.entities[task_index].versions[0].clone(); workspace.entities[task_index].versions.push(v); },
            10 => { let v = workspace.entities[binding_index].versions[0].clone(); workspace.entities[binding_index].versions.push(v); },
            11 => workspace.entities[task_index].versions[0].deleted = true,
            12 => workspace.entities[binding_index].versions[0].deleted = true,
            13 => workspace.entities[task_index].versions[0].payload.as_mut().unwrap()["sourceStatus"] = json!("not-json"),
            14 => workspace.entities[task_index].versions[0].payload.as_mut().unwrap()["sourceStatus"] = json!("[]"),
            15 => workspace.entities[task_index].versions[0].payload.as_mut().unwrap()["sourceId"] = json!("missing"),
            16 => workspace.entities[task_index].versions[0].payload.as_mut().unwrap()["id"] = json!("forged"),
            17 => workspace.entities[binding_index].versions[0].payload.as_mut().unwrap()["id"] = json!("forged"),
            18 => workspace.entities[binding_index].kind = EntityKind::Project,
            19 => workspace.entities[task_index].kind = EntityKind::Schedule,
            20 => workspace.entities[task_index].versions[0].payload = None,
            21 => workspace.entities[binding_index].versions[0].payload = None,
            _ => unreachable!(),
        }
        let original = workspace.clone(); let mut commands = vec![];
        assert_eq!(reconcile_missing(&workspace, &remote, &scopes(), &mut commands), 0, "case {case}");
        assert!(commands.is_empty(), "case {case}"); assert_eq!(workspace, original);
    }
}

// 验证保存来源缺失导致的完成状态后，常规提醒对账会取消待发提醒。
#[tokio::test]
async fn saved_missing_completion_cancels_pending_reminders_via_normal_reconciliation() {
    use crate::local_store::{Identity, LocalStore};
    let root = tempfile::tempdir().unwrap(); let id = uuid::Uuid::new_v4().to_string();
    let store = LocalStore::open(root.path(), &id, Identity { device_id: uuid::Uuid::new_v4().to_string(), secure_binding: "s".repeat(32) }).await.unwrap();
    let mut remote = snapshot(); remote.records.truncate(1);
    let current = store.load_workspace(&id).await.unwrap();
    let mut commands = map_records(&current, &remote);
    let task = commands.iter_mut().find(|command| command.kind == EntityKind::Task).unwrap();
    task.payload.as_mut().unwrap()["reminders"] = json!([{"minutesBefore":60}]);
    let preview = store.preview_import(ImportDraft { workspace_id: id.clone(), generation: "initial".into(), fingerprint: "initial".into(), commands }).await.unwrap();
    let current = store.apply_import(&preview.preview_id).await.unwrap();
    let now = chrono::DateTime::parse_from_rfc3339("2099-11-30T00:00:00Z").unwrap().to_utc();
    let jobs = store.reconcile_reminders(now).await.unwrap(); assert_eq!(jobs.len(), 1); assert_eq!(jobs[0].state, "pending");
    remote.records.clear(); let mut commands = vec![];
    assert_eq!(reconcile_missing(&current, &remote, &["assignments".into()], &mut commands), 1);
    let preview = store.preview_import(ImportDraft { workspace_id: id, generation: "missing".into(), fingerprint: "missing".into(), commands }).await.unwrap();
    assert_eq!((preview.updated, preview.deleted), (1, 0));
    let saved = store.apply_import(&preview.preview_id).await.unwrap();
    assert_eq!(saved.entities.iter().find(|entity| entity.kind == EntityKind::Task).unwrap().versions[0].payload.as_ref().unwrap()["status"], "done");
    let jobs = store.reconcile_reminders(now).await.unwrap(); assert_eq!(jobs.len(), 1); assert_eq!(jobs[0].state, "cancelled");
    assert!(store.claim_reminder(&jobs[0].id, now).await.unwrap().is_none());
}
