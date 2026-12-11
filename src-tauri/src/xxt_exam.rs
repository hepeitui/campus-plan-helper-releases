// 学习通考试列表解析：从表格结构提取只读考试记录、来源状态和可识别的时间信息。
// 静态校验链接与字段，不跟随操作链接，不把未知时间或关闭状态推断为本人完成。
//! Read-only table contract from Cooanyh/chaoxing-list; 不跟随任何操作链接。
use std::collections::HashSet;
use scraper::{Html, Selector, ElementRef};
use url::Url;
use crate::xxt_client::XxtRecord;
pub const EXAM_LIST: &str = "https://mooc1.chaoxing.com/exam-ans/exam/test/examcode/examlist?edition=1&nohead=0&fid=";
// 编译考试表格的固定 CSS 选择器；无效表达式属于代码错误。
fn selector(s: &str) -> Selector { Selector::parse(s).expect("static selector") }
// 合并表格元素及其子元素的文本，并将空白折叠成单个空格。
fn text(e: ElementRef<'_>) -> String {
    let mut result = String::new();
    for fragment in e.text() {
        for word in fragment.split_whitespace() {
            if !result.is_empty() { result.push(' '); }
            result.push_str(word);
        }
    }
    result
}
// 构造格式不受支持的错误，提醒调用方不要用此结果更新数据。
fn error() -> String { "XXT_FORMAT_UNSUPPORTED: 考试列表结构或分页未知，未修改数据".into() }
// 仅从已知格式的静态操作属性中提取字符串参数，不执行脚本。
fn literal_go(raw: &str) -> Option<&str> {
    let raw = raw.trim().strip_prefix("return ").unwrap_or(raw.trim());
    let raw = raw.strip_prefix("go(")?.trim_start();
    let quote = raw.chars().next()?;
    if quote != '\'' && quote != '"' { return None; }
    let rest = &raw[1..]; let end = rest.find(quote)?;
    let value = &rest[..end];
    if value.contains('\\') { return None; }
    let mut tail = rest[end+1..].trim_start();
    if let Some(second) = tail.strip_prefix(',') {
        let second = second.trim_start();
        tail = second.strip_prefix("'0'").or_else(|| second.strip_prefix("\"0\""))?.trim_start();
    }
    if !matches!(tail.trim(), ")" | ");" | ");return false;" | "); return false;") { return None; }
    Some(value)
}
// 从列表链接参数提取课程、班级和考试编号，组成稳定标识，不访问链接。
fn ids(raw: &str) -> Result<String,String> {
    let outer = Url::parse(raw).or_else(|_| Url::parse("https://mooc1.chaoxing.com").unwrap().join(raw)).map_err(|_| error())?;
    let params: std::collections::HashMap<_,_> = outer.query_pairs().into_owned().collect();
    let refer = params.get("refer").ok_or_else(error)?;
    let inner = Url::parse(refer).or_else(|_| outer.join(refer)).map_err(|_| error())?;
    let q: std::collections::HashMap<_,_> = inner.query_pairs().into_owned().collect();
    // 只接受非空的纯数字编号作为考试标识的组成部分。
    let valid = |s: &&String| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let exam = q.get("examId").filter(valid).ok_or_else(error)?;
    let course = q.get("courseId").or_else(|| params.get("moocId")).filter(valid).ok_or_else(error)?;
    let class = q.get("classId").or_else(|| params.get("clazzid")).filter(valid).ok_or_else(error)?;
    Ok(format!("{course}:{class}:{exam}"))
}
// 将带完整日期的考试时间转成东八区时间；没有匹配项就保留为未知。
fn time(raw: &str) -> Result<Option<String>,String> {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\d{4}-\d{1,2}-\d{1,2}\s+\d{1,2}:\d{2}(?::\d{2})?").unwrap());
    let Some(found) = PATTERN.find(raw) else { return Ok(None) };
    let value = chrono::NaiveDateTime::parse_from_str(found.as_str(), "%Y-%m-%d %H:%M:%S").or_else(|_| chrono::NaiveDateTime::parse_from_str(found.as_str(), "%Y-%m-%d %H:%M")).map_err(|_| error())?;
    Ok(Some(format!("{}+08:00", value.format("%Y-%m-%dT%H:%M:%S"))))
}
// 校验考试列表结构与分页完整性，再提取稳定标识、起止时间和作答状态。
pub fn parse_exams(body: &str) -> Result<Vec<XxtRecord>,String> {
    let doc = Html::parse_document(body);
    // 只有实际观察到的空列表占位提示，才能确认列表确实为空且已完整读取。
    for page in doc.select(&selector("[class*='pagin'], [class*='page'], [id*='pagin'], [id*='page'], [data-total], [data-page], [rel~='next']")) {
        if page.value().name() != "div" || page.value().attr("class") != Some("page")
            || page.value().attr("id").is_some()
            || page.value().attr("data-total").is_some() || page.value().attr("data-page").is_some()
            || page.value().attr("rel").is_some()
            || page.children().any(|child| child.value().is_element()) || !text(page).is_empty()
        { return Err(error()); }
    }
    let tables: Vec<_> = doc.select(&selector("table.dataTable")).collect();
    if tables.len() != 1 { return Err(error()); }
    let table = tables[0]; let rows = selector("tr"); let cells = selector("td");
    // 按列的含义分配位置：编号、考试名称、考试时间、时长、考试状态、作答状态、分数、方式和操作。
    let headers: Vec<_> = table.select(&selector("th")).map(text).collect();
    if !matches!(headers.len(), 9 | 10) { return Err(error()); }
    let mut columns = [None; 10];
    for (index, header) in headers.iter().enumerate() {
        let slot = match header.as_str() {
            "序号" | "编号" => 0, "考试名称" => 1, "考试时间" => 2,
            "时长" | "考试时长（分钟）" => 3, "考试状态" => 4, "作答状态" => 5,
            "分数" => 6, "方式" | "考试方式" => 7, "操作" => 8, "考试倒计时" => 9,
            _ => return Err(error()),
        };
        if columns[slot].replace(index).is_some() { return Err(error()); }
    }
    if columns[..9].iter().any(Option::is_none) { return Err(error()); }
    let mut records = Vec::new(); let mut seen = HashSet::new();
    for row in table.select(&rows) {
        let td: Vec<_> = row.select(&cells).collect();
        if !row.value().classes().any(|c| c == "dataTr") {
            if !td.is_empty() { return Err(error()); }
            continue;
        }
        if td.len() != headers.len() { return Err(error()); }
        // 根据已验证的列名映射取单元格，不依赖表格的列顺序。
        let cell = |slot: usize| td[columns[slot].expect("validated header")];
        let title = text(cell(1)); if title.is_empty() { return Err(error()); }
        let links: Vec<_> = cell(8).select(&selector("[onclick]")).filter_map(|a| a.value().attr("onclick")).collect();
        if links.len() != 1 { return Err(error()); }
        let id = ids(literal_go(links[0]).ok_or_else(error)?)?;
        if !seen.insert(id.clone()) { return Err(error()); }
        let raw_time = text(cell(2));
        let (start, due) = if let Some((a,b)) = raw_time.split_once('至').or_else(|| raw_time.split_once('~')).or_else(|| raw_time.split_once('～')) { (time(a)?, time(b)?) }
            else if raw_time.contains("结束") || raw_time.contains("截止") { (None,time(&raw_time)?) }
            else if raw_time.contains("开始") || raw_time.contains("开考") { (time(&raw_time)?,None) } else { (None,None) };
        if start.as_ref().zip(due.as_ref()).is_some_and(|(a,b)| a > b) { return Err(error()); }
        let status = text(cell(4)); let answer = text(cell(5));
        let completed = crate::xxt_client::submission_status(&answer);
        let notes = format!("考试时间：{raw_time}\n时长：{}\n考试状态：{status}\n作答状态：{answer}\n分数：{}\n方式：{}",text(cell(3)),text(cell(6)),text(cell(7)));
        records.push(XxtRecord { id,title,notes,start,due,date:None,due_estimate:None,category:"exams".into(),url:EXAM_LIST.into(),completed:completed == Some(true),source_completed:completed,source_closed:status.contains("已结束") });
        if records.len() > 500 { return Err(error()); }
    }
    if doc.select(&selector("tr.dataTr")).count() != records.len() { return Err(error()); }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TABLE: &str = include_str!("../tests/fixtures/xxt/exam-table.synthetic.html");
    // 验证考试标识不随排期变化、起止时间规范化，且记录不保留操作链接。
    #[test] fn normalized_stable_identity_and_times() {
        let items = parse_exams(TABLE).unwrap(); let a = &items[0];
        assert_eq!(a.id,"10:20:30"); assert_eq!(a.start.as_deref(),Some("2026-12-01T09:00:00+08:00"));
        assert_eq!(a.due.as_deref(),Some("2026-12-01T11:00:00+08:00")); assert_eq!(a.source_completed,Some(false));
        assert_eq!(a.url,EXAM_LIST); assert!(!a.url.contains("refer")); assert!(!a.notes.contains("examnotes"));
        let other = parse_exams(&TABLE.replace("examId%3D30","examId%3D31")).unwrap();
        assert_ne!(a.id,other[0].id);
        assert_eq!(a.id,parse_exams(&TABLE.replace("2026-12-01","2026-12-02")).unwrap()[0].id);
    }
    // 验证缺失起始或结束时间时只保留有依据的一端，不补全年份。
    #[test] fn absent_endpoint_is_not_fabricated() {
        let start = parse_exams(&TABLE.replace(" 至 2026-12-01 11:00"," 至 未定")).unwrap();
        assert!(start[0].start.is_some()); assert!(start[0].due.is_none());
        let end = parse_exams(&TABLE.replace("2026-12-01 09:00 至 ","未定 至 ")).unwrap();
        assert!(end[0].start.is_none()); assert!(end[0].due.is_some());
        let unknown = parse_exams(&TABLE.replace("2026-12-01","12-01")).unwrap();
        assert!(unknown[0].start.is_none()); assert!(unknown[0].due.is_none());
    }
    // 验证无效时间、重复考试、不完整分页和未知表格都被拒绝。
    #[test] fn unsupported_and_incomplete_pages_fail_closed() {
        for html in ["","<html>用户登录</html>","<html>验证码</html>","<table class='dataTable'>暂无考试</table>"] { assert!(parse_exams(html).is_err()); }
        for html in [TABLE.replace("examId%3D30","taskrefId%3D30"),TABLE.replace("<td>120分钟</td>",""),TABLE.replace("2026-12-01 11:00","2026-02-30 11:00"),format!("{TABLE}<a class='pagination'>下一页</a>"),TABLE.replace("</tbody>",&format!("{} </tbody>",TABLE.split("<tbody>").nth(1).unwrap().split("</tbody>").next().unwrap()))] { assert!(parse_exams(&html).is_err()); }
    }
    // 验证合法空表可读，作答状态与考试是否关闭分别记录。
    #[test] fn structured_synthetic_empty_and_source_state() {
        let empty = TABLE.split("<tbody>").next().unwrap().to_owned() + "<tbody></tbody></table>";
        assert!(parse_exams(&empty).unwrap().is_empty());
        let done = parse_exams(&TABLE.replace("未完成","待批阅").replace("未开始","已结束")).unwrap();
        assert_eq!(done[0].source_completed,Some(true)); assert!(done[0].source_closed);
        assert_eq!(parse_exams(&TABLE.replace("未完成","未知")).unwrap()[0].source_completed,None);
        for answer in ["已提交", "已完成", "批阅中", "待批阅"] {
            let record = parse_exams(&TABLE.replace("未完成", answer)).unwrap().remove(0);
            assert_eq!(record.source_completed, Some(true));
        }
        for answer in ["未提交", "待提交", "未完成"] {
            assert_eq!(parse_exams(&TABLE.replace("未完成", answer)).unwrap()[0].source_completed, Some(false));
        }
        assert_eq!(parse_exams(&TABLE.replace("未完成", "未提交（已完成部分）")).unwrap()[0].source_completed, None);
    }
    // 验证十列考试表可按列名解析，只有已知的空分页占位才被接受。
    #[test] fn observed_ten_column_contract_and_empty_page() {
        let html = include_str!("../tests/fixtures/xxt/exam-table-ten-columns.synthetic.html");
        let items = parse_exams(html).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "10:20:30");
        assert_eq!(items[1].id, "10:20:31");
        assert_eq!(items[0].start.as_deref(), Some("2026-12-01T09:00:00+08:00"));
        assert_eq!(items[0].due.as_deref(), Some("2026-12-01T11:00:00+08:00"));
        assert_eq!(items[0].source_completed, Some(false));
        assert!(!items[0].source_closed);
        assert_eq!(items[1].source_completed, Some(true));
        assert!(items[1].source_closed);
        assert_eq!(items[1].start.as_deref(), Some("2026-11-01T09:00:00+08:00"));
        assert_eq!(items[1].due.as_deref(), Some("2026-11-01T10:00:00+08:00"));
        assert!(items.iter().all(|item| item.url == EXAM_LIST && !item.notes.contains("examnotes")));
        assert!(items[1].notes.contains("考试状态：已结束"));
        for page in ["<div class='page'>下一页</div>", "<div class='page'><a href='?page=2'>2</a></div>", "<div class='page'><span></span></div>", "<div class='page' data-total='7'></div>", "<div class='page' data-page='1'></div>", "<a rel='next' href='?page=2'></a>"] {
            assert!(parse_exams(&html.replace("<div class=\"page\"></div>", page)).is_err());
        }
        for (old, new) in [("考试倒计时", "未知列"), ("考试倒计时", "考试名称"), ("<th>考试倒计时</th>", ""), ("go(", "dynamic(")] {
            assert!(parse_exams(&html.replace(old, new)).is_err());
        }
        let reordered = html.replace("<th>考试倒计时</th><th>考试状态</th>", "<th>考试状态</th><th>考试倒计时</th>")
            .replace("<td>尚未开始</td><td>未开始</td>", "<td>未开始</td><td>尚未开始</td>");
        assert!(parse_exams(&reordered).unwrap()[0].notes.contains("考试状态：未开始"));
    }
    // 验证仅静态且格式符合预期的操作属性可作为考试标识来源。
    #[test] fn go_accepts_only_static_verified_arguments() {
        for raw in ["go('url')", "go('url','0')", "go( 'url' , '0' );", "go(\"url\", \"0\")"] {
            assert_eq!(literal_go(raw), Some("url"));
        }
        for raw in ["go(url,'0')", "go('url', value)", "go('url','1')", "go('url','0', '0')", "go('url' + value)", "go('url','0');evil()", "go('u\\rl','0')", "go('url','\\0')"] {
            assert_eq!(literal_go(raw), None);
        }
    }
}
