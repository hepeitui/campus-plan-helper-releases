// SPDX-License-Identifier: AGPL-3.0-or-later
// 小组件只读投影：按当前日期展开课程、日程与任务，生成有限的展示条目。
// 应用例外、重复和完成状态，仅输出展示字段，不把完整工作区载荷序列化到 Android。
//! 只读且仅供显示的投影。不将工作区载荷序列化后传给 Android。
use crate::model::{EntityKind, Workspace};
use chrono::{DateTime, Datelike, Days, Duration, FixedOffset, Months, NaiveDate, NaiveTime, SecondsFormat, TimeZone, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Serialize)]
pub struct WidgetItem { pub id: String, pub title: String, pub detail: String }
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetSnapshot {
    pub date: String, pub week_start: String, pub week_end: String, pub updated_at: String,
    pub courses: Vec<WidgetItem>, pub today_tasks: Vec<WidgetItem>, pub week_tasks: Vec<WidgetItem>,
}
// 从记录载荷读取字符串字段，缺失或类型不符时视为空字符串。
fn text<'a>(v: &'a Value, key: &str) -> &'a str { v.get(key).and_then(Value::as_str).unwrap_or("") }
// 只接受标准 YYYY-MM-DD 日期，拒绝格式或日期值无效的输入。
fn date(s: &str) -> Option<NaiveDate> { if s.len()!=10 { return None } NaiveDate::parse_from_str(s,"%Y-%m-%d").ok().filter(|d|d.to_string()==s) }
// 返回小组件用于划分日期和周次的固定东八区偏移。
fn zone() -> FixedOffset { FixedOffset::east_opt(8*3600).unwrap() }
// 把日期转为东八区当天零点，用来设置展示区间边界。
fn midnight(d: NaiveDate) -> DateTime<FixedOffset> { zone().from_local_datetime(&d.and_hms_opt(0,0,0).unwrap()).single().unwrap() }
// 解析带时区的时间戳，并转换成小组件显示使用的东八区时间。
fn instant(s: &str) -> Option<DateTime<FixedOffset>> { DateTime::parse_from_rfc3339(s).ok().map(|v|v.with_timezone(&zone())) }
// 检查课程节次的时间是否为有效的 HH:MM。
fn time(s: &str) -> bool { s.len()==5 && NaiveTime::parse_from_str(s,"%H:%M").is_ok() }

// 排除无效或有冲突的记录，生成今日课程和日程、今日任务、本周任务的展示快照。
pub fn snapshot(workspace: &Workspace, now: DateTime<Utc>) -> WidgetSnapshot {
    let today=now.with_timezone(&zone()).date_naive();
    let monday=today-Duration::days(today.weekday().num_days_from_monday() as i64);
    let end=monday+Duration::days(7);
    let mut output=WidgetSnapshot { date:today.to_string(),week_start:monday.to_string(),week_end:(end-Duration::days(1)).to_string(),updated_at:now.to_rfc3339(),courses:vec![],today_tasks:vec![],week_tasks:vec![] };
    let entities: HashMap<_,_>=workspace.entities.iter().map(|e|(e.id.as_str(),e)).collect();
    let mut resolved=HashMap::new();
    let mut blocked=HashSet::new();
    let mut paused=HashSet::new();
    for entity in &workspace.entities {
        let Some(first)=entity.versions.first() else { blocked.insert(entity.id.as_str()); continue };
        let conflict=entity.versions.iter().any(|v|v.deleted!=first.deleted || v.payload!=first.payload);
        if conflict && entity.kind==EntityKind::CourseException {
            for version in &entity.versions { if let Some(id)=version.payload.as_ref().and_then(|p|p.get("courseId")).and_then(Value::as_str) { paused.insert(id); } }
        }
        if conflict || first.deleted || !first.payload.as_ref().is_some_and(Value::is_object) { blocked.insert(entity.id.as_str()); continue }
        resolved.insert(entity.id.as_str(),first.payload.as_ref().unwrap());
    }
    for kind in [EntityKind::Semester,EntityKind::Project,EntityKind::SourceBinding,EntityKind::Course,EntityKind::Task,EntityKind::CourseException] {
        for (&id,&payload) in &resolved {
            if entities[id].kind!=kind { continue }
            let parent=match kind { EntityKind::Course=>Some(("semesterId",EntityKind::Semester)),EntityKind::Task=>Some(("projectId",EntityKind::Project)),EntityKind::CourseException=>Some(("courseId",EntityKind::Course)),_=>None };
            if let Some((key,expected))=parent { let p=text(payload,key); if !p.is_empty() && (!entities.get(p).is_some_and(|e|e.kind==expected)||blocked.contains(p)) { blocked.insert(id); } }
            let source=text(payload,"sourceId");
            if entities.get(source).is_some_and(|e|e.kind==EntityKind::SourceBinding) && blocked.contains(source) { blocked.insert(id); }
        }
    }
    let mut courses=vec![];
    let mut tasks=vec![];
    for (&id,&payload) in &resolved {
        if blocked.contains(id) { continue }
        match entities[id].kind {
            EntityKind::Course if !paused.contains(id)=> {
                if let Some(semester)=resolved.get(text(payload,"semesterId")) {
                    let exceptions:Vec<_>=resolved.iter().filter(|(key,p)|entities[**key].kind==EntityKind::CourseException && !blocked.contains(**key) && text(p,"courseId")==id).map(|(&key,&p)|(key,p)).collect();
                    if let Some(items)=course_items(id,payload,semester,&exceptions,today) { courses.extend(items); }
                }
            },
            EntityKind::Schedule=> {
                if let Some(item)=schedule_item(id,payload,today) { courses.push(item); }
            },
            EntityKind::Task=>tasks.extend(task_items(id,payload,midnight(monday),midnight(end))),
            _=>{}
        }
    }
    courses.sort_by(|a,b|a.0.cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    output.courses=courses.into_iter().map(|(_,item)|item).collect();
    tasks.sort_by(|a,b|a.0.cmp(&b.0).then(a.2.id.cmp(&b.2.id)));
    let from=midnight(today); let to=from+Duration::days(1);
    for (start,finish,item) in tasks {
        if overlaps(start,finish,from,to) { output.today_tasks.push(WidgetItem{id:item.id.clone(),title:item.title.clone(),detail:item.detail.clone()}); }
        output.week_tasks.push(item);
    }
    output
}

// 用学期周次和节次展开课程，应用停课、调课及加课后仅输出今日场次。
fn course_items(id:&str,c:&Value,s:&Value,exceptions:&[(&str,&Value)],today:NaiveDate)->Option<Vec<(String,WidgetItem)>> {
    let first=date(text(s,"week1Monday"))?;
    let count=s.get("weekCount")?.as_u64()?;
    let weekday=c.get("weekday")?.as_u64()?;
    let low=c.get("startSection")?.as_u64()?; let high=c.get("endSection")?.as_u64()?;
    if text(s,"timezone")!="Asia/Shanghai" || text(s,"name").trim().is_empty() || first.weekday().num_days_from_monday()!=0 || !(1..=60).contains(&count) || !(1..=7).contains(&weekday) || low>high || low<1 || high>100 || text(c,"title").trim().is_empty() || text(c,"sourceId").is_empty() || !["ncst","file"].contains(&text(c,"source")) { return None }
    let mut sections=HashMap::new();
    for section in s.get("sections")?.as_array()? {
        let n=section.get("section")?.as_u64()?; let start=text(section,"start");let end=text(section,"end");
        if !(1..=100).contains(&n)||!time(start)||!time(end)||start>=end||sections.insert(n,(start,end)).is_some(){return None}
    }
    for n in low..=high { sections.get(&n)?; }
    let start=sections.get(&low)?.0;let finish=sections.get(&high)?.1;
    if start>=finish{return None}
    let mut occurrences:HashMap<String,(NaiveDate,String,String,String)>=HashMap::new();
    let mut previous=0;
    let weeks=c.get("weeks")?.as_array()?;if weeks.is_empty(){return None}
    for week in weeks {let w=week.as_u64()?;if w<=previous||w>count{return None}previous=w;let d=first+Duration::days(((w-1)*7+weekday-1) as i64);occurrences.insert(d.to_string(),(d,start.into(),finish.into(),format!("{id}:{d}")));}
    let mut changed=HashSet::new();
    for &(key,e) in exceptions {
        let original=date(text(e,"originalDate"))?.to_string();let kind=text(e,"kind");
        if kind!="extra" && (!occurrences.contains_key(&original)||!changed.insert(original.clone())) {return None}
        if kind=="cancel" { if ["date","start","end"].iter().any(|k|e.get(k).is_some_and(|v|!v.is_null())) {return None} occurrences.remove(&original); }
        else {
            if !["move","extra"].contains(&kind){return None}let d=date(text(e,"date"))?;let a=text(e,"start");let b=text(e,"end");if !time(a)||!time(b)||a>=b{return None}
            let occurrence_id=if kind=="extra"{key.to_owned()}else{format!("{id}:{original}")};
            occurrences.insert(if kind=="extra"{format!("extra:{key}")}else{original},(d,a.into(),b.into(),occurrence_id));
        }
    }
    Some(occurrences.into_values().filter(|(d,_,_,_)|*d==today).map(|(_,a,b,key)|{
        let detail=[format!("{a}–{b}"),text(c,"location").into(),text(c,"teacher").into()].into_iter().filter(|v|!v.is_empty()).collect::<Vec<String>>().join(" · ");
        (a,WidgetItem{id:key,title:text(c,"title").into(),detail})
    }).collect())
}

// 把与今天相交的有效日程转成展示条目，跨日场次按今天零点参与排序。
fn schedule_item(id:&str,s:&Value,today:NaiveDate)->Option<(String,WidgetItem)> {
    let start=instant(text(s,"start"))?;let end=instant(text(s,"end"))?;
    let from=midnight(today);let to=from+Duration::days(1);
    if end<=start || !overlaps(start,end,from,to) { return None }
    let detail=[format!("{}–{}",start.format("%Y-%m-%d %H:%M"),end.format("%Y-%m-%d %H:%M")),text(s,"location").into()].into_iter().filter(|v|!v.is_empty()).collect::<Vec<String>>().join(" · ");
    Some((start.max(from).format("%H:%M").to_string(),WidgetItem{id:id.into(),title:text(s,"title").into(),detail}))
}

// 判断时间范围是否与展示窗口重叠；瞬时事件按落在左闭右开区间内处理。
fn overlaps(start:DateTime<FixedOffset>,end:DateTime<FixedOffset>,from:DateTime<FixedOffset>,to:DateTime<FixedOffset>)->bool { start<to && (end>from || (end==start && start>=from)) }
// 展开窗口内未完成的重复或单次任务，以截止、开始或全天日期决定展示位置。
fn task_items(id:&str,t:&Value,from:DateTime<FixedOffset>,to:DateTime<FixedOffset>)->Vec<(DateTime<FixedOffset>,DateTime<FixedOffset>,WidgetItem)> {
    let mut result=vec![];
    let start_raw=text(t,"start");let due_raw=text(t,"due");let date_raw=text(t,"date");
    let start=if start_raw.is_empty(){None}else{let Some(v)=instant(start_raw) else{return result};Some(v)};
    let due=if due_raw.is_empty(){None}else{let Some(v)=instant(due_raw) else{return result};Some(v)};
    if start.zip(due).is_some_and(|(a,b)|b<a){return result}
    let base=match start.or(due).or_else(||date(date_raw).map(midnight)){Some(v)=>v,None=>return result};
    let all_day=start.is_none()&&due.is_none();
    let boundary=due.or(start).unwrap_or(base);
    let rule=t.get("recurrence").filter(|v|!v.is_null());
    let (unit,interval)=if let Some(r)=rule {let unit=text(r,"unit");let Some(n)=r.get("interval").and_then(Value::as_u64).filter(|n|(1..=1000).contains(n)) else{return result};if !["day","week","month"].contains(&unit){return result}(unit,n as i64)}else{("",1)};
    let until=if let Some(raw)=rule.map(|r|text(r,"until")).filter(|s|!s.is_empty()){let Some(d)=date(raw)else{return result};Some(d)}else{None};
    let lower=from-(boundary-base);
    let index_near=if unit=="month"{((lower.year()-base.year()) as i64*12+lower.month() as i64-base.month() as i64)/interval}else{(lower.date_naive()-base.date_naive()).num_days()/(interval*if unit=="week"{7}else{1})};
    let mut index=if rule.is_some(){(index_near-1).max(0)}else{0};
    loop {
        let shifted=match unit {"month"=>u32::try_from(index*interval).ok().and_then(|n|base.checked_add_months(Months::new(n))),"day"|"week"=>u64::try_from(index*interval*if unit=="week"{7}else{1}).ok().and_then(|n|base.checked_add_days(Days::new(n))),_=>Some(base)};
        let Some(shifted)=shifted else{break};
        if until.is_some_and(|d|shifted.date_naive()>d){break}
        let delta=shifted-base;
        let point=boundary+delta;
        if point>=to {break}
        let end=if all_day{point+Duration::days(1)}else{point};
        let original=if !start_raw.is_empty(){start_raw}else if !due_raw.is_empty(){due_raw}else{date_raw};
        let key=if index==0{original.to_owned()}else if all_day{shifted.date_naive().to_string()}else{shifted.to_rfc3339_opts(SecondsFormat::Millis,false)};
        let status=if rule.is_some(){t.get("occurrenceStatuses").and_then(|v|v.get(&key)).and_then(Value::as_str).unwrap_or("todo")}else{text(t,"status")};
        if status!="done" && overlaps(point,end,from,to) {
            // 将任务的时间格式化为小组件摘要里的月日和时分。
            let stamp=|v:DateTime<FixedOffset>|v.format("%m-%d %H:%M").to_string();
            let boundary=match (due,start) {(Some(b),_)=>format!("截止 {}",stamp(b+delta)),(None,Some(a))=>format!("开始 {}",stamp(a+delta)),_=>format!("{} 全天",shifted.format("%m-%d"))};
            let estimate=t.get("dueEstimate").filter(|e|index==0 && ["second","minute","hour","day"].contains(&text(e,"precision")) && if text(e,"precision")=="day"{due.is_none() && text(e,"value")==date_raw}else{!due_raw.is_empty() && text(e,"value")==due_raw});
            let detail=format!("{}{}{}",if estimate.is_some(){"预计 · "}else{""},boundary,if text(t,"location").is_empty(){String::new()}else{format!(" · {}",text(t,"location"))});
            result.push((point,end,WidgetItem{id:if rule.is_some(){format!("{id}/{key}")}else{id.into()},title:text(t,"title").into(),detail}));
        }
        if rule.is_none(){break}index+=1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    // 用给定实体构造测试工作区，在固定时刻生成可比较的小组件快照。
    fn project(entities:Value)->WidgetSnapshot {
        let w:Workspace=serde_json::from_value(json!({"workspaceId":"w","workspaceRevision":1,"deviceId":"d","settings":{"xxtEnabled":false},"entities":entities})).unwrap();
        snapshot(&w,"2026-11-30T01:00:00Z".parse().unwrap())
    }
    // 创建包含单个未删除版本的实体，供测试组装工作区记录。
    fn entity(id:&str,kind:&str,payload:Value)->Value { json!({"id":id,"kind":kind,"revision":1,"versions":[{"versionId":"v","clock":{},"deleted":false,"payload":payload}]}) }
    // 验证跨日重复任务按单次完成状态展示，且小组件快照不包含备注。
    #[test]
    fn recurring_cross_day_completion_and_privacy() {
        let s=project(json!([entity("t","task",json!({"title":"值班","notes":"secret","start":"2026-11-29T23:00:00+08:00","due":"2026-11-30T01:00:00+08:00","status":"done","recurrence":{"unit":"day","interval":1},"occurrenceStatuses":{"2026-11-30T23:00:00.000+08:00":"done"}}))]));
        assert_eq!(s.today_tasks.len(),1);assert_eq!(s.week_tasks.len(),6);
        assert!(s.today_tasks[0].detail.contains("截止 11-30 01:00"));
        assert!(!serde_json::to_string(&s).unwrap().contains("secret"));
    }
    // 验证缺少有效父记录或没有日期的任务不会出现在小组件里。
    #[test]
    fn blocked_parent_and_undated_source_are_not_displayed() {
        let s=project(json!([entity("t","task",json!({"title":"blocked","date":"2026-11-30","projectId":"missing"})),entity("u","task",json!({"title":"undated","sourceId":"local"})),entity("d","task",json!({"title":"全天","date":"2026-11-30"}))]));
        assert_eq!(s.today_tasks.len(),1);assert_eq!(s.today_tasks[0].title,"全天");
    }
    // 验证月末重复任务落到短月月底后，能按转换后的时间键识别已完成状态。
    #[test]
    fn month_clamping_and_original_offset_key_match_client() {
        let t=json!({"title":"月末","due":"1986-01-31T01:00:00Z","recurrence":{"unit":"month","interval":1},"occurrenceStatuses":{"2026-11-30T09:00:00.000+08:00":"done"}});
        assert!(task_items("t",&t,midnight(date("2026-11-30").unwrap()),midnight(date("2026-12-01").unwrap())).is_empty());
    }
    // 验证课表采用实际节次时间，调到次日或例外冲突的课程不出现在今日列表。
    #[test]
    fn course_moves_use_actual_times_and_conflicted_exceptions_pause_course() {
        let semester=entity("s","semester",json!({"name":"教学安排","timezone":"Asia/Shanghai","week1Monday":"2026-11-23","weekCount":2,"sections":[{"section":1,"start":"08:10","end":"08:55"},{"section":2,"start":"09:05","end":"09:50"}]}));
        let course=entity("c","course",json!({"semesterId":"s","title":"数学","sourceId":"local","source":"file","weekday":1,"startSection":1,"endSection":2,"weeks":[1,2]}));
        let normal=project(json!([semester.clone(),course.clone()]));
        assert_eq!(normal.courses[0].detail,"08:10–09:50");
        let moved=entity("e","course_exception",json!({"courseId":"c","kind":"move","originalDate":"2026-11-30","date":"2026-12-01","start":"13:20","end":"14:50"}));
        assert!(project(json!([semester.clone(),course.clone(),moved.clone()])).courses.is_empty());
        let mut conflict=moved;
        conflict["versions"].as_array_mut().unwrap().push(json!({"versionId":"v2","clock":{},"deleted":false,"payload":{"courseId":"c","kind":"cancel","originalDate":"2026-11-30"}}));
        assert!(project(json!([semester,course,conflict])).courses.is_empty());
    }
    // 验证日程和课程共用今日列表，区分零点边界且不输出日程备注。
    #[test]
    fn schedules_join_courses_with_half_open_boundaries_and_private_details() {
        let s=project(json!([
            entity("later","schedule",json!({"title":"后来","start":"2026-11-30T01:00:00+08:00","end":"2026-11-30T02:00:00+08:00"})),
            entity("cross","schedule",json!({"title":"跨日","start":"2026-11-29T23:30:00+08:00","end":"2026-11-30T00:30:00+08:00","location":"教室","notes":"private-note"})),
            entity("ended","schedule",json!({"title":"已结束","start":"2026-11-29T23:00:00+08:00","end":"2026-11-30T00:00:00+08:00"})),
            entity("tomorrow","schedule",json!({"title":"明日","start":"2026-12-01T00:00:00+08:00","end":"2026-12-01T01:00:00+08:00"}))
        ]));
        assert_eq!(s.courses.iter().map(|v|v.id.as_str()).collect::<Vec<_>>(),vec!["cross","later"]);
        assert_eq!(s.courses[0].detail,"2026-11-29 23:30–2026-11-30 00:30 · 教室");
        assert!(s.today_tasks.is_empty() && s.week_tasks.is_empty());
        assert!(!serde_json::to_string(&s).unwrap().contains("private-note"));
    }
    // 验证有版本冲突、已删除、缺少结束时间或时间倒序的日程不展示。
    #[test]
    fn schedule_conflicts_deletions_and_invalid_ranges_are_hidden() {
        let payload=json!({"title":"日程","start":"2026-11-30T09:00:00+08:00","end":"2026-11-30T10:00:00+08:00"});
        let mut conflict=entity("conflict","schedule",payload.clone());
        conflict["versions"].as_array_mut().unwrap().push(json!({"versionId":"other","clock":{},"deleted":true,"payload":null}));
        let mut deleted=entity("deleted","schedule",payload.clone());deleted["versions"][0]["deleted"]=json!(true);
        let mut reverse=payload.clone();reverse["end"]=json!("2026-11-30T08:00:00+08:00");
        let mut missing=payload;missing.as_object_mut().unwrap().remove("end");
        assert!(project(json!([conflict,deleted,entity("reverse","schedule",reverse),entity("missing","schedule",missing)])).courses.is_empty());
    }
    // 验证截止是一个时点；起止间隔很长时仍能找到首次发生，并正确处理完成状态和窗口边界。
    #[test]
    fn task_deadlines_are_points_and_long_windows_keep_first_occurrence() {
        let from=midnight(date("2026-12-01").unwrap());let to=from+Duration::days(1);
        let t=json!({"title":"长窗口","start":"2026-11-01T09:00:00+08:00","due":"2026-12-01T09:00:00+08:00","recurrence":{"unit":"day","interval":1,"until":"2026-11-01"}});
        let items=task_items("t",&t,from,to);
        assert_eq!(items.len(),1);assert_eq!(items[0].2.id,"t/2026-11-01T09:00:00+08:00");
        assert_eq!(items[0].0,items[0].1);assert_eq!(items[0].2.detail,"截止 12-01 09:00");
        let mut daily=t.clone();daily["recurrence"].as_object_mut().unwrap().remove("until");
        let daily_items=task_items("t",&daily,from,to);
        assert_eq!(daily_items.len(),1);assert_eq!(daily_items[0].2.id,items[0].2.id);
        daily["occurrenceStatuses"]=json!({"2026-11-01T09:00:00+08:00":"done"});
        assert!(task_items("t",&daily,from,to).is_empty());
        assert!(task_items("t",&t,to,to+Duration::days(1)).is_empty());
        let midnight_task=json!({"title":"零点","start":"2026-11-30T23:00:00+08:00","due":"2026-12-01T00:00:00+08:00"});
        assert_eq!(task_items("m",&midnight_task,from,to).len(),1);
        assert!(task_items("m",&midnight_task,from-Duration::days(1),from).is_empty());
        let snapshot=project(json!([entity("t","task",t)]));
        assert!(snapshot.today_tasks.is_empty());assert_eq!(snapshot.week_tasks.len(),1);
    }
}
