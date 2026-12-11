// SPDX-License-Identifier: AGPL-3.0-or-later
// 学习通来源缺失对账：仅对同账号且完整读取的分类检查已有来源绑定。
// 为确实消失的记录生成受保护变更，保留本地编辑、删除及未完整读取范围的数据。
use crate::{model::{Command, Entity, EntityKind, Workspace}, xxt_client::XxtSnapshot};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const ISSUER: &str = "https://i.chaoxing.com";
// 将来源账号或记录标识转换为与导入绑定一致的 SHA-256 十六进制摘要。
fn hash(value: &str) -> String { format!("{:x}", Sha256::digest(value.as_bytes())) }
// 仅从无版本冲突且未删除的实体中取出对象格式的数据。
fn live(entity: &Entity) -> Option<&Value> {
    if entity.versions.len() != 1 || entity.versions[0].deleted { return None; }
    entity.versions[0].payload.as_ref().filter(|value| value.is_object())
}

/// 只有成功完整读取原始数据的调用方，才能传入已完整读取的分类。
/// 按日期或资格筛选记录，必须在本次对账之后进行。
/// 来源记录缺失时将本地任务标为完成，但不代表该任务已在平台提交。
pub fn reconcile_missing(workspace: &Workspace, snapshot: &XxtSnapshot, complete_categories: &[String], commands: &mut Vec<Command>) -> usize {
    let selected: HashSet<&str> = complete_categories.iter().map(String::as_str)
        .filter(|category| matches!(*category, "assignments" | "exams" | "notices")).collect();
    if selected.is_empty() || snapshot.account_key.trim().is_empty() { return 0; }
    let account = hash(&format!("{ISSUER}:{}", snapshot.account_key));
    // 保留原始记录的标识；记录较早或没有日期，都不代表记录已消失。
    let present: HashSet<(&str, &str)> = snapshot.records.iter()
        .map(|record| (record.category.as_str(), record.id.as_str())).collect();
    let entities: HashMap<&str, &Entity> = workspace.entities.iter().map(|entity| (entity.id.as_str(), entity)).collect();
    let pending: HashSet<&str> = commands.iter().map(|command| command.id.as_str()).collect();
    let mut changes = Vec::new();
    for entity in &workspace.entities {
        if entity.kind != EntityKind::Task || pending.contains(entity.id.as_str()) { continue; }
        let Some(task) = live(entity) else { continue; };
        if !matches!(task["status"].as_str(), Some("todo" | "in_progress")) || task["id"].as_str() != Some(entity.id.as_str()) { continue; }
        let Some(binding_id) = task["sourceId"].as_str() else { continue; };
        let Some(binding_entity) = entities.get(binding_id).filter(|binding| binding.kind == EntityKind::SourceBinding) else { continue; };
        let Some(binding) = live(binding_entity) else { continue; };
        if binding["platform"] != "xxt" || binding["issuerOrigin"] != ISSUER || binding["accountKey"] != account
            || binding["entityKind"] != "task" || binding["entityId"].as_str() != Some(entity.id.as_str())
            || binding["id"].as_str() != Some(binding_id) { continue; }
        let Some(source) = binding["businessKey"].as_str() else { continue; };
        let Some((category, record_id)) = source.split_once(':') else { continue; };
        if record_id.is_empty() || !selected.contains(category) || present.contains(&(category, record_id)) { continue; }
        let identity = hash(&format!("{account}:{source}"));
        if entity.id.strip_prefix("xxt-") != Some(identity.as_str()) || binding_id.strip_prefix("xxt-binding-") != Some(identity.as_str()) { continue; }
        let Some(mut baseline) = task["sourceStatus"].as_str().and_then(|raw| serde_json::from_str::<Value>(raw).ok()).filter(Value::is_object) else { continue; };
        baseline["sourceMissing"] = Value::Bool(true);
        let mut payload = task.clone();
        payload["status"] = Value::String("done".into());
        payload["sourceStatus"] = Value::String(baseline.to_string());
        changes.push(Command { id: entity.id.clone(), kind: EntityKind::Task, deleted: false, payload: Some(payload) });
    }
    let count = changes.len();
    commands.extend(changes);
    count
}

#[cfg(test)]
#[path = "xxt_reconciliation_tests.rs"]
mod tests;
