// SPDX-License-Identifier: AGPL-3.0-or-later
// 写入前的领域校验：按实体类型检查封闭载荷、日期时间、重复规则及课程父级关系。
// 同一事务同时考虑已有工作区和待提交命令，非法输入在存储变更之前被拒绝。
use crate::model::{Command, EntityKind, Workspace};
use super::{Result, StoreError};
use serde_json::Value;

// 为非法实体载荷构造统一的存储错误。
fn invalid() -> StoreError { StoreError::InvalidPayload }
// 读取必填字符串；缺失、类型错误或全为空白时拒绝。
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(invalid)
}
// 读取必填无符号整数，并校验它落在给定闭区间内。
fn integer(v: &Value, key: &str, min: u64, max: u64) -> Result<u64> {
    v.get(key).and_then(Value::as_u64).filter(|n| *n >= min && *n <= max).ok_or_else(invalid)
}
// 检查字符串是否表示有效的 YYYY-MM-DD 日期。
fn date(s: &str) -> bool { s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok() }
// 检查字符串是否表示有效的 HH:MM 时刻。
fn time(s: &str) -> bool { s.len() == 5 && chrono::NaiveTime::parse_from_str(s, "%H:%M").is_ok() }
// 检查字符串能否解析为带时区的 RFC 3339 时间戳。
fn timestamp(s: &str) -> bool { chrono::DateTime::parse_from_rfc3339(s).is_ok() }
// 校验可选文本字段，只允许缺失、空值或字符串。
fn optional_text(v:&Value,key:&str)->Result<()> {
    if let Some(x)=v.get(key) { if !x.is_null() && !x.is_string() { return Err(invalid()); } } Ok(())
}
// 校验新提交的编辑命令，不允许直接写入旧事件类型。
pub(crate) fn validate(c: &Command) -> Result<()> {
    if c.kind==EntityKind::Event { return Err(invalid()); }
    validate_payload(&c.id,&c.kind,c.deleted,c.payload.as_ref())
}
// 按实体类型校验 ID、字段及取值，只允许删除版本不带载荷。
pub(crate) fn validate_payload(id:&str,kind:&EntityKind,deleted:bool,payload:Option<&Value>)->Result<()> {
    if id.trim().is_empty() || id.len()>256 { return Err(invalid()); }
    if deleted { return if payload.is_none() { Ok(()) } else { Err(invalid()) }; }
    let v=payload.filter(|v| v.is_object()).ok_or_else(invalid)?;
    if let Some(payload_id)=v.get("id") { if payload_id.as_str()!=Some(id) { return Err(invalid()); } }
    let allowed: &[&str] = match kind {
        EntityKind::Semester => &["id","name","timezone","week1Monday","weekCount","sections","importSourceKey"],
        EntityKind::Course => &["id","sourceId","semesterId","source","externalId","title","teacher","location","weekday","startSection","endSection","weeks","notes","reminders","importDetails"],
        EntityKind::CourseException => &["id","courseId","originalDate","kind","date","start","end","notes","reminders"],
        EntityKind::Task => &["id","title","status","projectId","notes","start","due","dueEstimate","reminders","sourceId","sourceStatus","date","location","legacyEventType","recurrence","occurrenceStatuses"],
        EntityKind::Schedule => &["id","title","start","end","notes","location","reminders"],
        EntityKind::Observance => &["id","title","date"],
        EntityKind::Event => &["id","title","date","start","end","notes","location","reminders","sourceId","sourceStatus","eventType"],
        EntityKind::Project => &["id","name","notes","color"],
        EntityKind::SourceBinding => &["id","platform","issuerOrigin","accountKey","entityId","businessKey","sourceId","entityKind"],
    };
    if v.as_object().unwrap().keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid());
    }
    match kind {
        EntityKind::Semester => {
            text(v,"name")?;
            optional_text(v,"importSourceKey")?;
            if v.get("importSourceKey").and_then(Value::as_str).is_some_and(|key|key.len()>256) { return Err(invalid()); }
            if text(v,"timezone")?!="Asia/Shanghai" || !date(text(v,"week1Monday")?) { return Err(invalid()); }
            let monday=chrono::NaiveDate::parse_from_str(text(v,"week1Monday")?,"%Y-%m-%d").map_err(|_|invalid())?;
            if chrono::Datelike::weekday(&monday)!=chrono::Weekday::Mon { return Err(invalid()); }
            integer(v,"weekCount",1,60)?;
            let sections=v.get("sections").and_then(Value::as_array).filter(|x|!x.is_empty()).ok_or_else(invalid)?;
            let mut seen=std::collections::BTreeSet::new();
            for section in sections {
                if section.as_object().ok_or_else(invalid)?.keys().any(|key|!["section","start","end"].contains(&key.as_str())) {return Err(invalid());}
                let n=integer(section,"section",1,100)?;
                let start=text(section,"start")?; let end=text(section,"end")?;
                if !seen.insert(n)||!time(start)||!time(end)||start>=end { return Err(invalid()); }
            }
        }
        EntityKind::Course => {
            for key in ["title","semesterId","sourceId"] { text(v,key)?; }
            if !matches!(text(v,"source")?,"ncst"|"file") { return Err(invalid()); }
            integer(v,"weekday",1,7)?;
            let start=integer(v,"startSection",1,100)?;
            if integer(v,"endSection",1,100)?<start { return Err(invalid()); }
            let weeks=v.get("weeks").and_then(Value::as_array).filter(|x|!x.is_empty()).ok_or_else(invalid)?;
            let mut previous=0;
            for week in weeks { let n=week.as_u64().filter(|n|*n>previous&&*n<=60).ok_or_else(invalid)?; previous=n; }
            for key in ["teacher","location","externalId","importDetails"] { optional_text(v,key)?; }
        }
        EntityKind::CourseException => {
            text(v,"courseId")?;
            if !date(text(v,"originalDate")?) { return Err(invalid()); }
            match text(v,"kind")? {
                "cancel" => { for key in ["date","start","end"] { if v.get(key).is_some_and(|x|!x.is_null()) { return Err(invalid()); } } }
                "move"|"extra" => {
                    let start=text(v,"start")?; let end=text(v,"end")?;
                    if !date(text(v,"date")?)||!time(start)||!time(end)||start>=end { return Err(invalid()); }
                }
                _ => return Err(invalid()),
            }
        }
        EntityKind::Task => {
            text(v,"title")?;
            if !matches!(text(v,"status")?,"todo"|"in_progress"|"done") { return Err(invalid()); }
            for key in ["start","due"] { if let Some(x)=v.get(key).filter(|x|!x.is_null()) { if !x.as_str().is_some_and(timestamp) { return Err(invalid()); } } }
            if let (Some(a),Some(b))=(v.get("start").and_then(Value::as_str),v.get("due").and_then(Value::as_str)) {
                if chrono::DateTime::parse_from_rfc3339(a).map_err(|_|invalid())?>chrono::DateTime::parse_from_rfc3339(b).map_err(|_|invalid())? { return Err(invalid()); }
            }
            for key in ["projectId","notes","sourceId","sourceStatus"] { optional_text(v,key)?; }
            for key in ["location","legacyEventType"] {optional_text(v,key)?;}
            if let Some(value)=v.get("date").filter(|value|!value.is_null()) {
                if !value.as_str().is_some_and(date) {return Err(invalid());}
            }
            if let Some(estimate)=v.get("dueEstimate").filter(|value|!value.is_null()) {
                let object=estimate.as_object().ok_or_else(invalid)?;
                if object.len()!=5 || object.keys().any(|key|!["value","observedAt","precision","basis","remaining"].contains(&key.as_str())) { return Err(invalid()); }
                let value=text(estimate,"value")?;
                let remaining=text(estimate,"remaining")?;
                if !timestamp(text(estimate,"observedAt")?) || remaining.len()>512 || !matches!(text(estimate,"basis")?,"server"|"local") { return Err(invalid()); }
                let valid=match text(estimate,"precision")? {
                    "day" => date(value) && v.get("date").and_then(Value::as_str)==Some(value) && v.get("due").is_none_or(Value::is_null),
                    "second"|"minute"|"hour" => timestamp(value) && v.get("due").and_then(Value::as_str)==Some(value),
                    _ => false,
                };
                if !valid { return Err(invalid()); }
            }
            if let Some(rule)=v.get("recurrence").filter(|value|!value.is_null()) {
                let object=rule.as_object().ok_or_else(invalid)?;
                if object.keys().any(|key|!["unit","interval","until"].contains(&key.as_str())) || !matches!(text(rule,"unit")?,"day"|"week"|"month") {return Err(invalid());}
                integer(rule,"interval",1,1000)?;
                let offset=chrono::FixedOffset::east_opt(8*3600).unwrap();
                let anchor=v.get("start").and_then(Value::as_str).or_else(||v.get("due").and_then(Value::as_str));
                let anchor=if let Some(anchor)=anchor {
                    chrono::DateTime::parse_from_rfc3339(anchor).map_err(|_|invalid())?.with_timezone(&offset).date_naive()
                } else {chrono::NaiveDate::parse_from_str(v.get("date").and_then(Value::as_str).ok_or_else(invalid)?,"%Y-%m-%d").map_err(|_|invalid())?};
                if let Some(until)=rule.get("until").filter(|value|!value.is_null()) {
                    let until=until.as_str().filter(|value|date(value)).ok_or_else(invalid)?;
                    if chrono::NaiveDate::parse_from_str(until,"%Y-%m-%d").map_err(|_|invalid())?<anchor {return Err(invalid());}
                }
            }
            if let Some(statuses)=v.get("occurrenceStatuses") {
                for (key,status) in statuses.as_object().ok_or_else(invalid)? {
                    if !(date(key)||timestamp(key)) || !matches!(status.as_str(),Some("todo"|"in_progress"|"done")) {return Err(invalid());}
                }
            }
        }
        EntityKind::Observance => {
            text(v,"title")?;
            if !date(text(v,"date")?) { return Err(invalid()); }
        }
        EntityKind::Schedule => {
            text(v,"title")?;
            let start=chrono::DateTime::parse_from_rfc3339(text(v,"start")?).map_err(|_|invalid())?;
            let end=chrono::DateTime::parse_from_rfc3339(text(v,"end")?).map_err(|_|invalid())?;
            if start>=end { return Err(invalid()); }
            for key in ["notes","location"] { optional_text(v,key)?; }
        }
        EntityKind::Event => {
            text(v,"title")?;
            if let Some(value)=v.get("date").filter(|value|!value.is_null()) {
                if !value.as_str().is_some_and(date) { return Err(invalid()); }
            }
            // 读取旧事件的可选起止时间，区分未填写和格式错误。
            let boundary=|key: &str| -> Result<Option<chrono::DateTime<chrono::FixedOffset>>> {
                v.get(key).filter(|value|!value.is_null()).map(|value| {
                    chrono::DateTime::parse_from_rfc3339(value.as_str().ok_or_else(invalid)?).map_err(|_|invalid())
                }).transpose()
            };
            match (boundary("start")?,boundary("end")?) {
                (None,None) if !v.get("date").and_then(Value::as_str).is_some_and(date) => return Err(invalid()),
                (Some(start),Some(end)) if start>=end => return Err(invalid()),
                _ => {}
            }
            for key in ["notes","location"] { optional_text(v,key)?; }
        }
        EntityKind::Project => { text(v,"name")?; optional_text(v,"notes")?; }
        EntityKind::SourceBinding => {
            for key in ["platform","issuerOrigin","accountKey","entityId","businessKey"] { text(v,key)?; }
            let account=text(v,"accountKey")?;
            if account.len()!=64 || !account.bytes().all(|b|b.is_ascii_hexdigit()) { return Err(invalid()); }
            if !text(v,"issuerOrigin")?.starts_with("https://") { return Err(invalid()); }
        }
    }
    for key in ["notes","color","sourceId","sourceStatus","eventType","entityKind"] {optional_text(v,key)?;}
    if let Some(reminders)=v.get("reminders") {
        let rules=reminders.as_array().ok_or_else(invalid)?;
        for rule in rules {
            if rule.as_object().ok_or_else(invalid)?.keys().any(|key|key!="minutesBefore") {return Err(invalid());}
            integer(rule,"minutesBefore",if *kind==EntityKind::Schedule {1} else {0},525600)?;
        }
    }
    Ok(())
}

// 优先采用同批命令里的父实体；否则读取现有版本，遇到内容冲突则拒绝。
// 只有恰好一个未删除的头版本时，才解析父记录。父记录缺失或只剩墓碑时，
// 刻意保留子记录，由各投影视图决定是否显示这些记录。
fn effective_parent<'a>(workspace: &'a Workspace, commands: &'a [Command], id: &str, kind: EntityKind) -> Result<Option<&'a Value>> {
    if let Some(command)=commands.iter().find(|c|c.id==id) {
        if command.kind!=kind { return Err(invalid()); }
        return Ok(if command.deleted { None } else { command.payload.as_ref() });
    }
    let Some(entity)=workspace.entities.iter().find(|e|e.id==id) else { return Ok(None); };
    if entity.kind!=kind { return Err(invalid()); }
    if entity.versions.is_empty() || crate::sync::merge::conflicted(&entity.versions) { return Err(StoreError::DependencyConflict); }
    let head=&entity.versions[0];
    Ok(if head.deleted { None } else { head.payload.as_ref() })
}

// 如果课程所引用的学期有效，校验起止节次是否存在且周次未超出学期。
fn course_parent(workspace:&Workspace,commands:&[Command],course:&Value)->Result<()> {
    let Some(semester)=effective_parent(workspace,commands,text(course,"semesterId")?,EntityKind::Semester)? else { return Ok(()); };
    let sections=semester.get("sections").and_then(Value::as_array).ok_or_else(invalid)?;
    for key in ["startSection","endSection"] {
        let section=integer(course,key,1,100)?;
        if !sections.iter().any(|s|s.get("section").and_then(Value::as_u64)==Some(section)) { return Err(invalid()); }
    }
    let count=integer(semester,"weekCount",1,60)?;
    if course.get("weeks").and_then(Value::as_array).ok_or_else(invalid)?.iter().any(|w|w.as_u64().is_none_or(|w|w>count)) { return Err(invalid()); }
    Ok(())
}

// 在提交前核对课程及调课的父级关系，包括被本批学期更改影响的已有课程。
pub(super) fn validate_transaction(workspace:&Workspace,commands:&[Command])->Result<()> {
    for command in commands.iter().filter(|c|!c.deleted) {
        let payload=command.payload.as_ref().ok_or_else(invalid)?;
        match command.kind {
            EntityKind::Course => course_parent(workspace,commands,payload)?,
            EntityKind::CourseException => {
                effective_parent(workspace,commands,text(payload,"courseId")?,EntityKind::Course)?;
            }
            _ => {}
        }
    }
    // 修改学期不得让本次导入范围之外的课程失效。
    for entity in workspace.entities.iter().filter(|e|e.kind==EntityKind::Course && !commands.iter().any(|c|c.id==e.id)) {
        for head in entity.versions.iter().filter(|h|!h.deleted) {
            if let Some(course)=&head.payload {
                if commands.iter().any(|c|c.kind==EntityKind::Semester && course.get("semesterId").and_then(Value::as_str)==Some(c.id.as_str())) {
                    course_parent(workspace,commands,course)?;
                }
            }
        }
    }
    Ok(())
}
