// SPDX-License-Identifier: AGPL-3.0-or-later
// 提醒持久化：从有效任务和日程生成候选，保存授权、提醒作业与站内通知记录。
// 事务认领与投递租约实现去重和崩溃恢复，完成、删除或冲突会使旧提醒失效。
use super::*;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS xxt_automation_settings(singleton INTEGER PRIMARY KEY CHECK(singleton=1),background_enabled INTEGER NOT NULL DEFAULT 0,system_notifications_enabled INTEGER NOT NULL DEFAULT 0,exact_reminders_enabled INTEGER NOT NULL DEFAULT 0);
INSERT OR IGNORE INTO xxt_automation_settings(singleton) VALUES(1);
CREATE TABLE IF NOT EXISTS reminder_jobs(id TEXT PRIMARY KEY,entity_id TEXT NOT NULL,anchor_at TEXT NOT NULL,minutes_before INTEGER NOT NULL,fire_at TEXT NOT NULL,state TEXT NOT NULL CHECK(state IN ('pending','posting','submitted','skipped','cancelled','failed','blocked')),lease_until TEXT,last_error TEXT,UNIQUE(entity_id,anchor_at,minutes_before));
CREATE INDEX IF NOT EXISTS reminder_jobs_due ON reminder_jobs(state,fire_at);
";
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct XxtAutomationSettings { pub background_enabled: bool, pub system_notifications_enabled: bool, pub exact_reminders_enabled: bool }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all="camelCase", default, deny_unknown_fields)]
pub struct XxtAutomationPatch { pub background_enabled: Option<bool>, pub system_notifications_enabled: Option<bool>, pub exact_reminders_enabled: Option<bool> }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct ReminderJob { pub id:String, pub entity_id:String, pub anchor_at:String, pub minutes_before:i64, pub fire_at:String, pub state:String, pub last_error:Option<String> }
#[derive(Clone, Debug)]
pub struct ClaimedReminder { pub job:ReminderJob, pub title:String, pub body:String, pub kind:String, pub system_enabled:bool }
struct Candidate { entity_id:String, anchor:DateTime<Utc>, minutes:i64, title:String, kind:&'static str }
// 只返回恰有一个当前版本且未删除的实体载荷。
fn live(entity:&Entity)->Option<&Value> { if entity.versions.len()!=1 || entity.versions[0].deleted {None} else {entity.versions[0].payload.as_ref()} }
// 为有效日程和仍开放的学习通作业、考试生成可去重的提醒候选。
fn candidates(workspace:&Workspace)->BTreeMap<String,Candidate> {
    let entities:BTreeMap<_,_>=workspace.entities.iter().map(|e|(e.id.as_str(),e)).collect();
    let mut result=BTreeMap::new();
    for entity in &workspace.entities {
        let Some(task)=live(entity) else {continue};
        if entity.kind==EntityKind::Schedule {
            let Some(anchor)=task["start"].as_str().and_then(|s|DateTime::parse_from_rfc3339(s).ok()).map(|d|d.with_timezone(&Utc)) else {continue};
            for rule in task["reminders"].as_array().into_iter().flatten() {
                let Some(minutes)=rule["minutesBefore"].as_i64().filter(|m|(1..=525600).contains(m)) else {continue};
                let id=format!("{:x}",Sha256::digest(format!("{}:{}:{}:{}",workspace.workspace_id,entity.id,anchor.to_rfc3339(),minutes).as_bytes()));
                result.insert(id,Candidate{entity_id:entity.id.clone(),anchor,minutes,title:task["title"].as_str().unwrap_or("").to_owned(),kind:"schedule_start"});
            }
            continue
        }
        if entity.kind!=EntityKind::Task {continue}
        if task["status"]=="done" {continue}
        let Some(binding)=task["sourceId"].as_str().and_then(|id|entities.get(id)).filter(|e|e.kind==EntityKind::SourceBinding).and_then(|e|live(e)) else {continue};
        if binding["platform"]!="xxt" || binding["entityId"].as_str()!=Some(entity.id.as_str()) || binding["entityKind"]!="task" {continue}
        let Some(key)=binding["businessKey"].as_str() else {continue};
        let baseline=match &task["sourceStatus"] {Value::String(s)=>serde_json::from_str::<Value>(s).unwrap_or(Value::Null),value=>value.clone()};
        if baseline["sourceCompleted"]==true || baseline["sourceClosed"]==true {continue}
        let (field,kind)=if key.starts_with("assignments:") {("due","xxt_deadline")} else if key.starts_with("exams:") {("start","xxt_exam_start")} else {continue};
        let Some(anchor)=task[field].as_str().and_then(|s|DateTime::parse_from_rfc3339(s).ok()).map(|d|d.with_timezone(&Utc)) else {continue};
        for rule in task["reminders"].as_array().into_iter().flatten() {
            let Some(minutes)=rule["minutesBefore"].as_i64().filter(|m|*m>=0) else {continue};
            let id=format!("{:x}",Sha256::digest(format!("{}:{}:{}:{}",workspace.workspace_id,entity.id,anchor.to_rfc3339(),minutes).as_bytes()));
            result.insert(id,Candidate{entity_id:entity.id.clone(),anchor,minutes,title:task["title"].as_str().unwrap_or("").to_owned(),kind});
        }
    }
    result
}
// 将数据库查询结果的一行映射为提醒作业。
fn row_job(row:sqlx::sqlite::SqliteRow)->ReminderJob {ReminderJob{id:row.get("id"),entity_id:row.get("entity_id"),anchor_at:row.get("anchor_at"),minutes_before:row.get("minutes_before"),fire_at:row.get("fire_at"),state:row.get("state"),last_error:row.get("last_error")}}
impl LocalStore {
    // 读取学习通后台运行、系统通知和精确提醒的本地开关。
    pub async fn load_xxt_automation_settings(&self)->Result<XxtAutomationSettings> {
        let row=sqlx::query("SELECT * FROM xxt_automation_settings WHERE singleton=1").fetch_one(&self.pool).await?;
        Ok(XxtAutomationSettings{background_enabled:row.get("background_enabled"),system_notifications_enabled:row.get("system_notifications_enabled"),exact_reminders_enabled:row.get("exact_reminders_enabled")})
    }
    // 在存储操作锁下保存自动化开关，并返回已保存的设置。
    pub async fn configure_xxt_automation(&self,settings:XxtAutomationSettings)->Result<XxtAutomationSettings> {
        let _guard=self.gate.lock().await;
        sqlx::query("UPDATE xxt_automation_settings SET background_enabled=?,system_notifications_enabled=?,exact_reminders_enabled=? WHERE singleton=1").bind(settings.background_enabled).bind(settings.system_notifications_enabled).bind(settings.exact_reminders_enabled).execute(&self.pool).await?;
        Ok(settings)
    }
    // 按当前记录重算提醒作业，取消失效作业并跳过错过的提醒。
    pub async fn reconcile_reminders(&self,now:DateTime<Utc>)->Result<Vec<ReminderJob>> {
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?;
        let candidates=candidates(&workspace);
        let existing=sqlx::query("SELECT id FROM reminder_jobs WHERE state IN ('pending','posting','failed')").fetch_all(&mut *tx).await?;
        for row in existing {let id:String=row.get("id");if !candidates.contains_key(&id) {sqlx::query("UPDATE reminder_jobs SET state='cancelled',lease_until=NULL WHERE id=?").bind(id).execute(&mut *tx).await?;}}
        let mut reached:BTreeMap<String,i64>=BTreeMap::new();
        for candidate in candidates.values() {if candidate.anchor>now && candidate.anchor-ChronoDuration::minutes(candidate.minutes)<=now {reached.entry(candidate.entity_id.clone()).and_modify(|m|*m=(*m).min(candidate.minutes)).or_insert(candidate.minutes);}}
        for (id,candidate) in candidates {
            let fire=candidate.anchor-ChronoDuration::minutes(candidate.minutes);
            let skip=candidate.anchor<=now || (fire<=now && reached.get(candidate.entity_id.as_str()).is_some_and(|m|candidate.minutes>*m));
            let state=if skip {"skipped"} else {"pending"};
            sqlx::query("INSERT INTO reminder_jobs(id,entity_id,anchor_at,minutes_before,fire_at,state) VALUES(?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET state=CASE WHEN reminder_jobs.state IN ('submitted','blocked','skipped') THEN reminder_jobs.state WHEN reminder_jobs.state='posting' AND reminder_jobs.lease_until>? THEN reminder_jobs.state ELSE excluded.state END")
                .bind(id).bind(candidate.entity_id).bind(candidate.anchor.to_rfc3339()).bind(candidate.minutes).bind(fire.to_rfc3339()).bind(state).bind(now.to_rfc3339()).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE outbox SET processed=1 WHERE processed=0 AND kind='rebuild_reminders'").execute(&mut *tx).await?;
        let rows=sqlx::query("SELECT * FROM reminder_jobs ORDER BY fire_at,id").fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(row_job).collect())
    }
    // 用限时租约认领仍有效且已到触发时间的提醒，并去重写入站内通知。
    pub async fn claim_reminder(&self,id:&str,now:DateTime<Utc>)->Result<Option<ClaimedReminder>> {
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?;
        let candidates=candidates(&workspace);
        let Some(candidate)=candidates.get(id) else {sqlx::query("UPDATE reminder_jobs SET state='cancelled',lease_until=NULL WHERE id=? AND state NOT IN ('submitted','blocked','skipped')").bind(id).execute(&mut *tx).await?;tx.commit().await?;return Ok(None)};
        let Some(row)=sqlx::query("SELECT * FROM reminder_jobs WHERE id=?").bind(id).fetch_optional(&mut *tx).await? else {return Ok(None)};
        let job=row_job(row);
        if candidate.anchor-ChronoDuration::minutes(candidate.minutes)>now {return Ok(None)}
        // 即使操作系统直接回调了过期的提醒，也按同样的规则跳过错过的提醒档位。
        if candidate.anchor<=now || candidates.values().any(|other|other.entity_id==candidate.entity_id && other.minutes<candidate.minutes && other.anchor-ChronoDuration::minutes(other.minutes)<=now) {
            sqlx::query("UPDATE reminder_jobs SET state='skipped',lease_until=NULL WHERE id=? AND state IN ('pending','failed','posting')").bind(id).execute(&mut *tx).await?;
            tx.commit().await?;return Ok(None)
        }
        let changed=sqlx::query("UPDATE reminder_jobs SET state='posting',lease_until=?,last_error=NULL WHERE id=? AND (state IN ('pending','failed') OR (state='posting' AND lease_until<=?))")
            .bind((now+ChronoDuration::seconds(45)).to_rfc3339()).bind(id).bind(now.to_rfc3339()).execute(&mut *tx).await?.rows_affected();
        if changed==0 {return Ok(None)}
        let body=match candidate.kind {"schedule_start"=>format!("日程即将开始：{}",candidate.title),"xxt_exam_start"=>format!("考试即将开始：{}",candidate.title),_=>format!("作业即将截止：{}",candidate.title)};
        let payload=json!({"title":candidate.title,"body":body,"occurredAt":now.to_rfc3339(),"anchorAt":candidate.anchor.to_rfc3339()});
        let prefix=if candidate.kind=="schedule_start" {"schedule-reminder"} else {"xxt-reminder"};
        sqlx::query("INSERT OR IGNORE INTO notification_events(id,entity_id,kind,payload) VALUES(?,?,?,?)").bind(format!("{prefix}:{id}")).bind(&candidate.entity_id).bind(candidate.kind).bind(payload.to_string()).execute(&mut *tx).await?;
        let enabled:bool=sqlx::query_scalar("SELECT system_notifications_enabled FROM xxt_automation_settings WHERE singleton=1").fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(ClaimedReminder{job,title:candidate.title.clone(),body,kind:candidate.kind.into(),system_enabled:enabled}))
    }
    // 记录正在投递的提醒结果，同时释放租约并保存错误信息。
    pub async fn finish_reminder(&self,id:&str,state:&str,error:Option<&str>)->Result<()> {
        if !matches!(state,"submitted"|"blocked"|"failed") {return Err(StoreError::InvalidPayload)}
        sqlx::query("UPDATE reminder_jobs SET state=?,lease_until=NULL,last_error=? WHERE id=? AND state='posting'").bind(state).bind(error).bind(id).execute(&self.pool).await?;Ok(())
    }
    // 调度失败时，把错误记到所有尚待处理的提醒上。
    pub async fn record_reminder_schedule_error(&self,error:&str)->Result<()> {sqlx::query("UPDATE reminder_jobs SET last_error=? WHERE state='pending'").bind(error).execute(&self.pool).await?;Ok(())}
}
