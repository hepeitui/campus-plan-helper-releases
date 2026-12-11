// 课表分享载荷校验：按封闭结构解析学期、课程和例外，逐项验证日期、周次与时间。
// 限制载荷大小及引用关系，拒绝未知字段或无效课程数据，不在此执行工作区写入。
use serde::Deserialize;
const MAX: usize = 4 * 1024 * 1024;
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
struct Share { #[serde(rename="type")] kind:String, version:u8, workspace_id:String, created_at:String, semesters:Vec<Semester>, courses:Vec<Course>, exceptions:Vec<Exception> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
struct Semester { id:String,name:String,timezone:String,week1_monday:String,week_count:u8,sections:Vec<Section>,import_source_key:Option<String> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {section:u8,start:String,end:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
struct Course {id:String,source_id:String,semester_id:String,source:String,external_id:Option<String>,title:String,teacher:Option<String>,location:Option<String>,weekday:u8,start_section:u8,end_section:u8,weeks:Vec<u8>,import_details:Option<String>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
struct Exception {id:String,course_id:String,original_date:String,kind:String,date:Option<String>,start:Option<String>,end:Option<String>}
// 确认时间是严格的 ASCII HH:MM 格式，且处在 24 小时制范围内。
fn clock(s:&str)->bool {s.len()==5&&s.as_bytes().iter().enumerate().all(|(i,b)|if i==2 {*b==b':'}else{b.is_ascii_digit()})&&s[..2].parse::<u8>().is_ok_and(|n|n<24)&&s[3..].parse::<u8>().is_ok_and(|n|n<60)}
// 确认日期真实有效，并严格使用 YYYY-MM-DD 的格式。
fn date(s:&str)->bool {chrono::NaiveDate::parse_from_str(s,"%Y-%m-%d").is_ok_and(|d|d.format("%Y-%m-%d").to_string()==s)}
// 只接受有界的课表分享数据，并核对学期、课程和例外的格式及引用关系。
pub fn validate_payload(payload:&str)->Result<(),String> {
    // 返回不带输入内容的统一校验错误，避免把分享载荷写进错误信息。
    let invalid=||"INVALID_TIMETABLE_SHARE".to_string();
    if payload.len()>MAX {return Err(invalid());}
    let share:Share=serde_json::from_str(payload).map_err(|_|invalid())?;
    if share.kind!="campus-planner.calendar-share"||share.version!=1||share.workspace_id.is_empty()||chrono::DateTime::parse_from_rfc3339(&share.created_at).is_err(){return Err(invalid());}
    let mut ids=std::collections::HashSet::new();
    for id in share.semesters.iter().map(|s|&s.id).chain(share.courses.iter().map(|c|&c.id)).chain(share.exceptions.iter().map(|e|&e.id)) {if id.is_empty()||id.len()>256||!ids.insert(id){return Err(invalid());}}
    if share.semesters.len()>10000||share.courses.len()>10000||share.exceptions.len()>10000{return Err(invalid());}
    for s in &share.semesters {
        use chrono::Datelike;
        if s.name.trim().is_empty()||s.timezone!="Asia/Shanghai"||!date(&s.week1_monday)||chrono::NaiveDate::parse_from_str(&s.week1_monday,"%Y-%m-%d").map_err(|_|invalid())?.weekday()!=chrono::Weekday::Mon||!(1..=60).contains(&s.week_count)||s.sections.is_empty(){return Err(invalid());}
        let mut seen=std::collections::HashSet::new();
        for t in &s.sections {if !(1..=100).contains(&t.section)||!seen.insert(t.section)||!clock(&t.start)||!clock(&t.end)||t.start>=t.end{return Err(invalid());}}
    }
    for c in &share.courses {
        let s=share.semesters.iter().find(|s|s.id==c.semester_id).ok_or_else(invalid)?;
        if c.title.trim().is_empty()||c.source_id.trim().is_empty()||!matches!(c.source.as_str(),"file"|"ncst")||!(1..=7).contains(&c.weekday)||c.start_section<1||c.start_section>c.end_section||c.end_section>100||c.weeks.is_empty()||c.weeks.iter().any(|w|*w<1||*w>s.week_count)||c.weeks.windows(2).any(|w|w[0]>=w[1]) {return Err(invalid());}
        for n in c.start_section..=c.end_section {if !s.sections.iter().any(|t|t.section==n){return Err(invalid());}}
        if s.sections.iter().find(|t|t.section==c.start_section).unwrap().start>=s.sections.iter().find(|t|t.section==c.end_section).unwrap().end{return Err(invalid());}
    }
    for e in &share.exceptions {if !share.courses.iter().any(|c|c.id==e.course_id)||!date(&e.original_date)||!matches!(e.kind.as_str(),"cancel"|"move"|"extra"){return Err(invalid());} if e.kind!="cancel" {let (Some(d),Some(start),Some(end))=(&e.date,&e.start,&e.end)else{return Err(invalid());};if !date(d)||!clock(start)||!clock(end)||start>=end{return Err(invalid());}}}
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    // 用有效课表作对照，检查私有字段、超限数据和无效课表引用会被拒绝。
    #[test] fn rejects_private_fields_and_invalid_utf8_shape(){
        let empty=r#"{"type":"campus-planner.calendar-share","version":1,"workspaceId":"source","createdAt":"2026-11-28T00:00:00Z","semesters":[],"courses":[],"exceptions":[]}"#;
        assert!(validate_payload(empty).is_ok());
        for xxt in ["null", "{}", "{\"credentials\":{\"username\":\"student\",\"password\":\"secret\"}}", "{\"records\":{\"format\":3,\"workspaceId\":\"source\",\"entities\":[]}}"] {
            let error=validate_payload(&empty.replace("\"exceptions\":[]",&format!("\"exceptions\":[],\"xxt\":{xxt}"))).unwrap_err();
            assert_eq!(error,"INVALID_TIMETABLE_SHARE");
        }
        assert!(validate_payload(&empty.replace("\"exceptions\":[]","\"exceptions\":[],\"password\":\"secret\"")).is_err());
        assert!(validate_payload(&"x".repeat(MAX+1)).is_err());
        assert!(!clock("é:00"));
        let course=r#"{"type":"campus-planner.calendar-share","version":1,"workspaceId":"sender","createdAt":"2026-11-28T00:00:00Z","semesters":[{"id":"s","name":"秋季","timezone":"Asia/Shanghai","week1Monday":"2026-09-07","weekCount":20,"sections":[{"section":1,"start":"08:35","end":"09:20"}]}],"courses":[{"id":"c","sourceId":"c","semesterId":"s","source":"file","externalId":null,"title":"数学","teacher":null,"location":null,"weekday":1,"startSection":1,"endSection":1,"weeks":[1,2]}],"exceptions":[{"id":"e","courseId":"c","kind":"move","originalDate":"2026-09-07","date":"2026-09-08","start":"10:15","end":"11:00"}]}"#;
        assert!(validate_payload(course).is_ok());
        assert!(validate_payload(&course.replace("\"weeks\":[1,2]","\"weeks\":[21]")).is_err());
        assert!(validate_payload(&course.replace("\"endSection\":1","\"endSection\":2")).is_err());
        assert!(validate_payload(&course.replace("\"semesterId\":\"s\"","\"semesterId\":\"missing\"")).is_err());
        assert!(validate_payload(&course.replace("\"title\":\"数学\"","\"title\":\"数学\",\"cookie\":\"secret\"")).is_err());
    }
    // 确认含学习记录和凭据的分享载荷会被拒绝，且错误不会包含其中的秘密。
    #[test] fn rejects_learning_records_without_echoing_secrets(){
        let payload=r#"{"type":"campus-planner.calendar-share","version":1,"workspaceId":"source","createdAt":"2026-11-28T00:00:00Z","semesters":[],"courses":[],"exceptions":[],"xxt":{"credentials":{"username":"private-student","password":"private-password"},"records":{"format":3,"workspaceId":"source","entities":[{"id":"task","kind":"task","versions":[]}]}}}"#;
        assert_eq!(validate_payload(payload).unwrap_err(),"INVALID_TIMETABLE_SHARE");
    }
}
