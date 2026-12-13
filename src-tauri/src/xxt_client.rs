// 学习通只读采集客户端：在明确的 HTTPS 路由范围内读取课程、作业、考试和通知列表。
// 作业仅按列表筛选后读取作答时间；考试只读列表，不执行脚本或提交操作。
//! Read-only contracts adapted from DanMo661/xuexitong-cli (MIT).
//! Source: https://github.com/DanMo661/xuexitong-cli/blob/main/xuexitong_mcp/client.py
//! Attribution/license: licenses/xuexitong-cli-MIT.txt. 这些都是不保证稳定的内部接口。
use std::{collections::HashSet, sync::{Arc, LazyLock}, time::Duration};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{sync::Mutex, time::{Instant, sleep, timeout}};
use url::Url;

mod work_time;

const BASE: &str = "https://i.chaoxing.com/base";
const LIMIT: usize = 4 * 1024 * 1024;
const COOKIE_HOSTS: &[&str] = &["i.chaoxing.com", "mooc2-ans.chaoxing.com", "mooc1.chaoxing.com", "mooc1-1.chaoxing.com", "notice.chaoxing.com"];
const WORK_HOSTS: &[&str] = &["mooc1.chaoxing.com", "mooc1-1.chaoxing.com", "mooc2-ans.chaoxing.com"];
/// 对原生端的每个读取地址，分别向浏览器查询适用的 Cookie。
pub const COOKIE_CAPTURE_URLS: &[&str] = &[
    BASE,
    "https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata",
    "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu",
    "https://mooc1.chaoxing.com/visit/stucoursemiddle",
    "https://mooc1.chaoxing.com/mooc2/work/list",
    "https://mooc1.chaoxing.com/mooc2/work/task",
    "https://mooc1.chaoxing.com/mooc2/work/dowork",
    "https://mooc1.chaoxing.com/mooc-ans/mooc2/work/task",
    "https://mooc1.chaoxing.com/mooc-ans/mooc2/work/dowork",
    "https://notice.chaoxing.com/pc/notice/getNoticeList",
    "https://mooc1.chaoxing.com/exam-ans/exam/test/examcode/examlist",
];
#[derive(Clone, Serialize, Deserialize)]
pub struct XxtCookie { pub name: String, pub value: String, pub domain: String, pub path: String, pub secure: bool }
#[derive(Clone, Serialize, Deserialize)]
pub struct XxtRecord { pub id: String, pub title: String, pub notes: String, pub due: Option<String>, #[serde(default)] pub date: Option<String>, #[serde(default, rename="dueEstimate")] pub due_estimate: Option<DueEstimate>, #[serde(default)] pub start: Option<String>, pub category: String, pub url: String, #[serde(default)] pub completed: bool, #[serde(default, rename="sourceCompleted")] pub source_completed: Option<bool>, #[serde(default, rename="sourceClosed")] pub source_closed: bool }
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct DueEstimate { pub value: String, pub observed_at: String, pub precision: EstimatePrecision, pub basis: EstimateBasis, pub remaining: String }
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all="lowercase")]
pub enum EstimatePrecision { Second, Minute, Hour, Day }
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all="lowercase")]
pub enum EstimateBasis { Server, Local }
struct ResponseTime { observed: chrono::DateTime<chrono::Utc>, basis: EstimateBasis }
// 优先用响应头的服务器时间作为估算基准，缺失或无效时才取本机接收时间。
fn response_time(date: Option<&str>, received: impl FnOnce() -> chrono::DateTime<chrono::Utc>) -> ResponseTime {
    match date.and_then(|value|chrono::DateTime::parse_from_rfc2822(value).ok()) {
        Some(observed) => ResponseTime { observed:observed.to_utc(), basis:EstimateBasis::Server },
        None => ResponseTime { observed:received(), basis:EstimateBasis::Local },
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct XxtSnapshot { pub account_key: String, pub account_label: String, pub records: Vec<XxtRecord> }
pub type XxtError = String;
#[derive(Clone, Serialize, Deserialize)]
pub struct XxtFetchCursor {
    pub categories: Vec<String>,
    pub account_key: Option<String>,
    pub account_label: String,
    pub records: Vec<XxtRecord>,
    #[serde(default)]
    pub transient_error: Option<String>,
    stage: u8,
    courses: Vec<(String,String,String,String)>,
    course_index: usize,
    work_ids: Option<Vec<String>>,
    work_index: usize,
    notice_cursor: String,
    notice_page: usize,
    notice_seen: HashSet<String>,
    seen: HashSet<String>,
}
pub enum XxtBatch { Pending(XxtFetchCursor, Vec<XxtRecord>), Complete(XxtSnapshot) }
impl XxtFetchCursor {
    // 校验读取分类非空、有效且不重复，再创建从头读取的检查点。
    pub fn new(categories: Vec<String>) -> Result<Self,String> {
        if categories.is_empty() || categories.iter().any(|c| !matches!(c.as_str(),"assignments"|"exams"|"notices")) || categories.iter().collect::<HashSet<_>>().len() != categories.len() { return Err("请选择有效且不重复的作业、考试或通知分类".into()); }
        Ok(Self { categories,account_key:None,account_label:String::new(),records:Vec::new(),transient_error:None,stage:0,courses:Vec::new(),course_index:0,work_ids:None,work_index:0,notice_cursor:String::new(),notice_page:0,notice_seen:HashSet::new(),seen:HashSet::new() })
    }
    // 收录一条记录前，检查同一分类下的稳定标识是否重复以及数量是否超限。
    fn push(&mut self, item: XxtRecord) -> Result<(),String> {
        if !self.seen.insert(format!("{}:{}",item.category,item.id)) { return Err("学习通稳定ID重复，无法确认读取完整性".into()); }
        if self.records.len() >= 3500 || (item.category == "assignments" && self.records.iter().filter(|r| r.category == "assignments").count() >= 500) { return Err("学习通记录超过安全上限".into()); }
        self.records.push(item); Ok(())
    }
}
pub struct XxtClient { client: reqwest::Client, jar: Arc<reqwest::cookie::Jar>, last_request: Mutex<Option<Instant>>, round: Mutex<()>, diagnostics: Option<Arc<crate::xxt_diagnostics::XxtDiagnostics>>, #[cfg(test)] transport: Option<Mutex<std::collections::VecDeque<(String, String)>>>, #[cfg(test)] transport_time: Option<(Option<String>, chrono::DateTime<chrono::Utc>)>, #[cfg(test)] fresh_transport: Option<reqwest::Client> }
// 读取尚未完成便被丢弃时（包括达到整体超时时限），必须保留最后记录的
// 字节数。不得保留响应头、载荷或未经脱敏的 URL。
struct BodyObservation<'a> { log: Option<&'a crate::xxt_diagnostics::XxtDiagnostics>, id: u64, hop: usize, method: &'static str, url: &'a Url, status: u16, started: Instant, metrics: crate::xxt_diagnostics::BodyMetrics }
impl Drop for BodyObservation<'_> {
    // 正文读取结束或被取消时，补齐耗时指标并记录最后一次观测结果。
    fn drop(&mut self) {
        if let Some(log) = self.log {
            let mut metrics = self.metrics;
            metrics.elapsed_ms = self.started.elapsed().as_millis();
            metrics.max_idle_ms = metrics.max_idle_ms.max(metrics.elapsed_ms.saturating_sub(metrics.last_progress_ms));
            log.body(self.id, self.hop, self.method, self.url, self.status, metrics);
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum RetryClass { Never, PartialGetBody }
macro_rules! re {
    ($pattern:literal) => {{
        static REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("fixed regex"));
        &*REGEX
    }};
}
// 用读取时刻和列表剩余时长估算东八区截止时间，只保留原文支持的精度。
fn estimate_remaining(text: &str, time: &ResponseTime) -> Option<DueEstimate> {
    use chrono::{Datelike, Timelike};
    let raw = text.trim();
    let captures = re!(r"^剩余\s*(?:(\d+)天)?\s*(?:(\d+)小时)?\s*(?:(\d+)分钟)?\s*(?:(\d+)秒)?\s*$").captures(raw)?;
    let mut seconds = 0_i64;
    let mut precision = None;
    for (index, multiplier, unit) in [(1,86400,EstimatePrecision::Day),(2,3600,EstimatePrecision::Hour),(3,60,EstimatePrecision::Minute),(4,1,EstimatePrecision::Second)] {
        if let Some(value) = captures.get(index) {
            seconds = seconds.checked_add(value.as_str().parse::<i64>().ok()?.checked_mul(multiplier)?)?;
            precision = Some(unit);
        }
    }
    let precision = precision?;
    let local = time.observed.checked_add_signed(chrono::Duration::try_seconds(seconds)?)?.with_timezone(&chrono::FixedOffset::east_opt(8*3600)?);
    if local.year() > 9999 { return None; }
    let value = if precision == EstimatePrecision::Day { local.format("%Y-%m-%d").to_string() } else {
        let local = local.with_nanosecond(0)?;
        let local = if precision == EstimatePrecision::Hour { local.with_minute(0)?.with_second(0)? } else if precision == EstimatePrecision::Minute { local.with_second(0)? } else { local };
        local.to_rfc3339()
    };
    Some(DueEstimate { value, observed_at:time.observed.to_rfc3339(), precision, basis:time.basis, remaining:raw.into() })
}
macro_rules! capture {
    ($text:expr, $pattern:literal) => { re!($pattern).captures($text).map(|c| decode(&c[1])) };
}
// 将 HTML 实体还原为原本的字符，例如把 &amp; 还原为 &。
fn decode(text: &str) -> String { html_escape::decode_html_entities(text).into_owned() }
// 去掉脚本、样式和 HTML 标签，解码实体后整理为可显示的纯文本。
fn plain(text: &str) -> String {
    let scripts = re!(r"(?is)<script\b[^>]*>.*?</script>|<style\b[^>]*>.*?</style>");
    let clean = scripts.replace_all(text, " ");
    let decoded = decode(&re!(r"(?s)<[^>]*>").replace_all(&clean, " "));
    let mut result = String::with_capacity(decoded.len());
    for word in decoded.split_whitespace() {
        if !result.is_empty() { result.push(' '); }
        result.push_str(word);
    }
    result
}
// 仅匹配解析后的完整域名或子域名，不用 URL 字符串或任意后缀判断来源。
fn chaoxing_https(url: &Url) -> bool {
    url.scheme() == "https" && url.port_or_known_default() == Some(443)
        && url.username().is_empty() && url.password().is_none()
        && url.domain().is_some_and(|host| host == "chaoxing.com"
            || (host.ends_with(".chaoxing.com") && !host.split('.').any(str::is_empty)))
}

// 账号身份只从固定来源核验；业务节点可变，但可请求的只读路径不变。
fn allowed(url: &Url) -> bool {
    chaoxing_https(url) && match url.path() {
        "/base" => url.host_str() == Some("i.chaoxing.com"),
        "/mooc2-ans/visit/courselistdata" | "/mooc2-ans/mycourse/stu"
        | "/exam-ans/exam/test/examcode/examlist" | "/visit/stucoursemiddle"
        | "/mooc2/work/list" | "/pc/notice/getNoticeList" => true,
        _ => false,
    }
}
// 作业入口不加入通用白名单。只有从本条列表记录发起的 GET 才能进入对应作答页。
#[derive(Clone, Copy)]
enum ReadScope<'a> {
    List,
    TimedList,
    Work { id: &'a str, course: &'a str, class: &'a str },
}

impl ReadScope<'_> {
    fn permits(self, url: &Url, hop: usize, post: bool) -> bool {
        let Self::Work { id, course, class } = self else { return allowed(url); };
        if post || !chaoxing_https(url) || !url.host_str().is_some_and(|host| WORK_HOSTS.contains(&host)) {
            return false;
        }
        let path = url.path().strip_prefix("/mooc-ans").unwrap_or(url.path());
        if !matches!((hop, path), (0, "/mooc2/work/task") | (1, "/mooc2/work/dowork")) {
            return false;
        }
        let mut found = false;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "workId" | "workid" if found || value != id => return false,
                "workId" | "workid" => found = true,
                "courseId" | "courseid" if value != course => return false,
                "classId" | "classid" | "clazzid" if value != class => return false,
                _ => {}
            }
        }
        found
    }
}

// 解析地址并校验只读访问范围，进入请求流程前就拒绝无效链接。
fn checked_url(raw: &str) -> Result<Url, String> { let u = Url::parse(raw).map_err(|_| "学习通链接格式已变化".to_string())?; if !allowed(&u) { return Err("学习通返回了不允许访问的链接".into()); } Ok(u) }
// 只修正已受信任的 HTTPS 响应中指向同一端点的协议降级。
// 初始 URL 使用 HTTP，或重定向到其他端点，仍一律拒绝。
fn upgrade_same_endpoint(current: &Url, target: &Url) -> Option<Url> {
    if !allowed(current) || target.scheme() != "http" || target.port_or_known_default() != Some(80)
        || !target.username().is_empty() || target.password().is_some()
        || target.host_str() != current.host_str() || target.path() != current.path() { return None; }
    let mut upgraded = target.clone();
    upgraded.set_scheme("https").ok()?;
    allowed(&upgraded).then_some(upgraded)
}
// 识别需要本人验证、会话过期或无权访问的页面，不把通知正文里的普通文字当作验证提示。
fn check_body(body: &str) -> Result<(), String> {
    // JSON 通知正文中正常情况下也可能提到验证码或登录页面。
    if body.trim_start().starts_with('{') || body.trim_start().starts_with('[') { return Ok(()); }
    let document = body.contains("<html") || body.contains("<!DOCTYPE") || body.contains("<form");
    if (body.contains("9010") && body.contains("验证码")) || (document && body.contains("antispiderShowVerify")) { return Err("学习通要求本人验证，请通过官方 App 完成验证后再试".into()); }
    if body.contains("没有此页面访问权限") { return Err("学习通页面无权访问".into()); }
    if document && re!(r#"(?is)<form\b[^>]*action\s*=\s*["'](?:https://passport2\.chaoxing\.com)?/fanyalogin(?:[?"'])"#).is_match(body) { return Err("XXT_AUTH_REQUIRED: 学习通会话已过期，请更新本机登录凭据".into()); }
    Ok(())
}
// 从列表原文提取明确写出的截止时刻并标注东八区，不补推年份。
fn deadline(text: &str) -> Option<String> {
    // 只有明确给出的年份才可信；上游经常省略年份。
    let raw = capture!(text, r"作答时间[:：]\s*\d{4}-\d{1,2}-\d{1,2}\s+\d{1,2}:\d{2}\s*至\s*(\d{4}-\d{1,2}-\d{1,2}\s+\d{1,2}:\d{2})")
        .or_else(|| capture!(text, r"(?:截止时间|截止日期|截止)[:：]\s*(\d{4}-\d{1,2}-\d{1,2}\s+\d{1,2}:\d{2})"))?;
    let local = chrono::NaiveDateTime::parse_from_str(&raw, "%Y-%m-%d %H:%M").ok()?;
    Some(format!("{}+08:00", local.format("%Y-%m-%dT%H:%M:%S")))
}
// 将列表状态映射为已提交、未提交或未知，不从标题和备注推断。
pub(crate) fn submission_status(status: &str) -> Option<bool> {
    // 只根据列表中的状态标签判断是否已提交，不根据标题或备注判断。
    match status.trim() {
        "已完成" | "已提交" | "待批阅" | "批阅中" | "已批阅" | "已批改" | "作业已提交（待批阅）" => Some(true),
        "未完成" | "未提交" | "待提交" | "未交" | "待完成" | "待作答" | "未作答" | "进行中" | "已截止（未交）" => Some(false),
        _ => None,
    }
}
// 用账号页中的非零用户编号确认身份，并提取显示名称及可选的机构编号。
fn profile(body: &str) -> Result<(String, String, Option<String>), String> {
    let uid = capture!(body, r"var\s+uid\s*=\s*'?(\d+)'?").filter(|s| s != "0").ok_or("无法验证学习通账号：缺少 uid，请重新登录")?;
    let label = capture!(body, r#"aria-label="账号：([^"<]+)"#).or_else(|| capture!(body, r"账号：([^<\s]+)")).unwrap_or_else(|| format!("学习通 {uid}"));
    let fid = capture!(body, r##""fid"\s*:\s*"?(\d+)"?"##).or_else(|| capture!(body, r"var\s+fid\s*=\s*'(\d+)'"));
    Ok((uid, label, fid))
}
// 根据输入框的 id 读取并解码 value，用于提取课程页的只读列表参数。
fn hidden(body: &str, name: &str) -> Option<String> {
    for tag in re!(r"(?is)<input\b[^>]*>").find_iter(body) {
        let attrs: std::collections::HashMap<_, _> = re!(r#"([\w-]+)\s*=\s*["']([^"']*)["']"#).captures_iter(tag.as_str()).map(|c| (c[1].to_lowercase(), decode(&c[2]))).collect();
        if attrs.get("id").is_some_and(|v| v == name) { return attrs.get("value").cloned(); }
    }
    None
}
// 校验采集到的 Cookie 并恢复到原主机和路径，不扩大其发送范围。
fn cookie_jar(cookies: Vec<XxtCookie>) -> Result<Arc<reqwest::cookie::Jar>, String> {
    let jar = Arc::new(reqwest::cookie::Jar::default());
    for c in cookies {
        // `domain` 是向浏览器查询时指定的确切目标源，不是浏览器 Cookie 的
        // Domain 属性。不得扩大仅限原主机的浏览器 Cookie 的发送范围。
        let domain = c.domain.as_str();
        if !COOKIE_HOSTS.contains(&domain) { return Err("登录 Cookie 来源域无效".into()); }
        if c.name.is_empty() || c.name.chars().any(|x| x.is_control() || "=;, ".contains(x)) || c.value.chars().any(|x| x.is_control() || ";".contains(x)) || !c.path.starts_with('/') || c.path.contains([';', '\r', '\n']) { return Err("登录 Cookie 格式无效".into()); }
        let origin = Url::parse(&format!("https://{domain}/")).map_err(|_| "登录 Cookie 域无效")?;
        jar.add_cookie_str(&format!("{}={}; Path={}; {}", c.name, c.value, c.path, if c.secure {"Secure"} else {""}), &origin);
    }
    Ok(jar)
}
// 新业务节点不参与会话，即使服务端设置了 Domain=chaoxing.com 的共享 Cookie。
struct SessionCookies(Arc<reqwest::cookie::Jar>);

impl reqwest::cookie::CookieStore for SessionCookies {
    fn cookies(&self, url: &Url) -> Option<reqwest::header::HeaderValue> {
        if !COOKIE_HOSTS.contains(&url.host_str()?) { return None; }
        self.0.cookies(url)
    }

    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &reqwest::header::HeaderValue>, url: &Url) {
        if url.host_str().is_some_and(|host| COOKIE_HOSTS.contains(&host)) {
            self.0.set_cookies(headers, url);
        }
    }
}

fn read_transport(jar: &Arc<reqwest::cookie::Jar>) -> reqwest::ClientBuilder {
    reqwest::Client::builder().cookie_provider(Arc::new(SessionCookies(jar.clone())))
        .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 CampusPlanner/0.1 read-only")
}

impl XxtClient {
    // 从采集到的会话 Cookie 创建学习通只读客户端。
    pub fn new(cookies: Vec<XxtCookie>) -> Result<Self, String> {
        Self::from_jar(cookie_jar(cookies)?)
    }
    // 用既有会话创建带请求超时的客户端，重定向留给只读校验流程处理。
    pub(crate) fn from_jar(jar: Arc<reqwest::cookie::Jar>) -> Result<Self, String> {
        let client = read_transport(&jar).build().map_err(|_| "无法创建学习通连接")?;
        Ok(Self { client, jar, last_request: Mutex::new(None), round: Mutex::new(()), diagnostics: None, #[cfg(test)] transport:None, #[cfg(test)] transport_time:None, #[cfg(test)] fresh_transport: None })
    }
    // 按允许的读取地址收集适用的会话 Cookie，保留对应的主机和路径范围以便恢复。
    pub fn session_cookies(&self) -> Result<Vec<XxtCookie>, String> {
        use reqwest::cookie::CookieStore;
        let mut result = Vec::new();
        for raw in COOKIE_CAPTURE_URLS {
            let url = Url::parse(raw).map_err(|_| "学习通会话地址无效")?;
            if let Some(header) = self.jar.cookies(&url) {
                for pair in header.to_str().map_err(|_| "学习通会话格式无效")?.split(';') {
                    let (name, value) = pair.trim().split_once('=').ok_or("学习通会话格式无效")?;
                    result.push(XxtCookie { name: name.into(), value: value.into(), domain: url.host_str().ok_or("学习通会话域无效")?.into(), path: url.path().into(), secure: true });
                }
            }
        }
        Ok(result)
    }
    // 创建按请求路径和顺序返回预设正文的测试客户端。
    #[cfg(test)]
    pub(crate) fn fixture(responses: Vec<(String, String)>) -> Self {
        let mut client = Self::new(vec![]).unwrap();
        client.transport = Some(Mutex::new(responses.into()));
        client
    }
    // 为该客户端启用可选的脱敏请求诊断。
    pub(crate) fn with_diagnostics(mut self, diagnostics: Arc<crate::xxt_diagnostics::XxtDiagnostics>) -> Self { self.diagnostics = Some(diagnostics); self }
    // 仅在启用诊断时转交请求事件，由日志模块脱敏后写入。
    fn diagnostic(&self, id: u64, hop: usize, method: &'static str, kind: &'static str, reason: &'static str, source: Option<&Url>, target: Option<&Url>, status: Option<u16>) {
        if let Some(log) = &self.diagnostics { log.event(id, hop, method, kind, reason, source, target, status); }
    }
    // 执行只读请求并仅返回校验通过的正文，不收集时间基准。
    async fn request(&self, url: Url, form: Option<&[(&str, &str)]>) -> Result<String, String> { self.request_response(url, form, ReadScope::List).await.map(|(body,_)|body) }
    // 限制请求耗时并记录结果；仅允许正文部分收到的合规 GET 通过新连接重试一次。
    async fn request_response(&self, url: Url, form: Option<&[(&str, &str)]>, scope: ReadScope<'_>) -> Result<(String, Option<ResponseTime>), String> {
        #[cfg(test)]
        if let Some(transport) = &self.transport {
            if !scope.permits(&url, 0, form.is_some()) { return Err("测试transport拒绝非只读地址".into()); }
            let (path,body) = transport.lock().await.pop_front().ok_or("测试transport未配置响应")?;
            if path != url.path() { return Err("测试transport请求顺序不符".into()); }
            check_body(&body)?; let time = if matches!(scope, ReadScope::TimedList) { let (date,received)=self.transport_time.as_ref().ok_or("测试transport未配置时间")?; Some(response_time(date.as_deref(),||*received)) } else { None }; return Ok((body,time));
        }
        let mut fresh = None;
        for attempt in 0..2 {
            let id = crate::xxt_diagnostics::XxtDiagnostics::request_id();
            let mut hop = 0;
            let mut current = url.clone();
            let mut retry = RetryClass::Never;
            let transport = fresh.as_ref().unwrap_or(&self.client);
            let result = match timeout(Duration::from_secs(20), self.request_inner(transport, &mut current, form, id, &mut hop, scope, &mut retry)).await {
                Ok(result) => result,
                Err(_) => { self.diagnostic(id, hop, if hop == 0 && form.is_some() { "POST" } else { "GET" }, "timeout", "request_deadline", Some(&current), None, None); Err("学习通请求失败或超时".to_string()) }
            };
            self.diagnostic(id, hop, if hop == 0 && form.is_some() { "POST" } else { "GET" }, "complete", if result.is_ok() { "success" } else { "failed" }, Some(&current), None, None);
            if result.is_err() && attempt == 0 && form.is_none() && retry == RetryClass::PartialGetBody {
                #[cfg(test)]
                let replacement = self.fresh_transport.clone().map(Ok).unwrap_or_else(|| self.fresh_client());
                #[cfg(not(test))]
                let replacement = self.fresh_client();
                if let Ok(client) = replacement {
                    self.diagnostic(id, hop, "GET", "retry", "partial_body_fresh_connection", Some(&current), None, Some(200));
                    fresh = Some(client);
                    continue;
                }
            }
            return result;
        }
        unreachable!("at most two request attempts")
    }
    // 用同一份会话创建独立的连接池，供符合条件的重试使用。
    fn fresh_client(&self) -> Result<reqwest::Client, reqwest::Error> {
        read_transport(&self.jar).build()
    }
    // 逐跳校验并限速发送请求，只有完整且通过检查的正文才交给解析流程。
    async fn request_inner(&self, transport: &reqwest::Client, url: &mut Url, form: Option<&[(&str, &str)]>, id: u64, current_hop: &mut usize, scope: ReadScope<'_>, retry: &mut RetryClass) -> Result<(String, Option<ResponseTime>), String> {
        let identity_request = url.path() == "/base";
        for hop in 0..=5 {
            *current_hop = hop;
            *retry = RetryClass::Never;
            let method = if hop == 0 && form.is_some() { "POST" } else { "GET" };
            let permitted = scope.permits(url, hop, form.is_some()) && (!identity_request || url.path() == "/base");
            if !permitted { self.diagnostic(id, hop, method, "allowlist_rejected", "unauthorized_url", Some(url), None, None); return Err("学习通重定向到非授权地址，已停止读取".into()); }
            let mut last = self.last_request.lock().await;
            if let Some(at) = *last { sleep(Duration::from_secs(1).saturating_sub(at.elapsed())).await; }
            *last = Some(Instant::now());
            self.diagnostic(id, hop, method, "start", "request", Some(url), None, None);
            let started = Instant::now();
            let builder = if hop == 0 { if let Some(form) = form { transport.post(url.clone()).form(form) } else { transport.get(url.clone()) } } else { transport.get(url.clone()) };
            let mut response = builder.send().await.map_err(|error| {
                self.diagnostic(id, hop, method, if error.is_timeout() { "timeout" } else { "network_error" }, if error.is_timeout() { "transport_timeout" } else if error.is_connect() { "connect" } else { "transport" }, Some(url), None, None);
                if !error.is_timeout() && error.is_connect() { "XXT_NETWORK: 学习通连接失败，请检查网络或代理后重试" } else { "学习通请求失败或超时" }
            })?;
            let status = response.status().as_u16();
            self.diagnostic(id, hop, method, "response", "http_response", Some(url), None, Some(status));
            if response.status().is_redirection() {
                let location = response.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or("学习通重定向缺少地址")?;
                let target = url.join(location).map_err(|_| "学习通重定向地址无效")?;
                self.diagnostic(id, hop, method, "redirect", "http_redirect", Some(url), Some(&target), Some(status));
                let target = if let Some(upgraded) = upgrade_same_endpoint(url, &target) {
                    self.diagnostic(id, hop, method, "redirect_upgrade", "same_endpoint_https", Some(&target), Some(&upgraded), Some(status));
                    upgraded
                } else { target };
                if chaoxing_https(&target) && target.host_str() == Some("passport2.chaoxing.com") && target.path() == "/login" {
                    return Err("XXT_AUTH_REQUIRED: 学习通会话已过期，请更新本机登录凭据".into());
                }
                *url = target;
                if url.path().contains("antispider") { self.diagnostic(id, hop, method, "captcha", "redirect_challenge", Some(url), None, Some(status)); return Err("学习通要求本人验证，请通过官方 App 完成验证后再试".into()); }
                continue;
            }
            if !response.status().is_success() {
                return Err(match status {
                    500..=599 => format!("XXT_HTTP_SERVER: 学习通服务器异常（HTTP {status}），不是密码错误，请稍后重试"),
                    429 => format!("XXT_HTTP_RATE_LIMIT: 学习通请求过于频繁（HTTP {status}），请稍后重试"),
                    401 | 403 => format!("XXT_HTTP_ACCESS: 学习通访问受限（HTTP {status}），请通过官方 App 检查访问权限后重试"),
                    _ => format!("XXT_HTTP_REJECTED: 学习通服务器拒绝请求（HTTP {status}）"),
                });
            }
            if response.content_length().is_some_and(|n| n > LIMIT as u64) { return Err("学习通响应超过安全上限".into()); }
            let response_time = matches!(scope, ReadScope::TimedList).then(|| response_time(response.headers().get(reqwest::header::DATE).and_then(|value|value.to_str().ok()), chrono::Utc::now));
            let mut observation = BodyObservation { log: self.diagnostics.as_deref(), id, hop, method, url, status, started, metrics: crate::xxt_diagnostics::BodyMetrics {
                version: match response.version() { reqwest::Version::HTTP_10 => "http10", reqwest::Version::HTTP_11 => "http11", reqwest::Version::HTTP_2 => "http2", reqwest::Version::HTTP_3 => "http3", _ => "other" },
                framing: if response.headers().contains_key(reqwest::header::TRANSFER_ENCODING) { "transfer_encoding" } else if response.content_length().is_some() { "content_length" } else { "unspecified" },
                expected_bytes: response.content_length(), received_bytes: 0, elapsed_ms: 0, headers_ms: started.elapsed().as_millis(), last_progress_ms: started.elapsed().as_millis(), chunk_count: 0, max_idle_ms: 0, outcome: "cancelled",
            }};
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|error| {
                observation.metrics.outcome = if error.is_timeout() { "timeout" } else if error.is_decode() { "framing_or_decode_error" } else { "transport_error" };
                self.diagnostic(id, hop, method, if error.is_timeout() { "timeout" } else { "network_error" }, if error.is_timeout() { "body_timeout" } else { "body_transport" }, Some(url), None, Some(status));
                "读取学习通响应失败"
            })? {
                observation.metrics.received_bytes += chunk.len();
                if status == 200 && form.is_none() && !matches!(scope, ReadScope::Work { .. }) && !chunk.is_empty() { *retry = RetryClass::PartialGetBody; }
                let now = started.elapsed().as_millis();
                observation.metrics.max_idle_ms = observation.metrics.max_idle_ms.max(now.saturating_sub(observation.metrics.last_progress_ms));
                observation.metrics.last_progress_ms = now;
                observation.metrics.chunk_count += 1;
                if bytes.len() + chunk.len() > LIMIT { *retry = RetryClass::Never; observation.metrics.outcome = "size_limit"; return Err("学习通响应超过安全上限".into()); }
                bytes.extend_from_slice(&chunk);
                // 识别到拒绝访问的提示时，可以在传输完成前停止读取；
                // 不完整的文档绝不能作为读取成功的依据。
                // 作业正文可能很大且不重试；仅在完整接收后检查一次。
                if matches!(scope, ReadScope::Work { .. }) { continue; }
                if let Ok(partial) = std::str::from_utf8(&bytes) {
                    if let Err(error) = check_body(partial) {
                        *retry = RetryClass::Never;
                        observation.metrics.outcome = "body_rejected";
                        self.diagnostic(id, hop, method, "body_rejected", "body_check", Some(url), None, Some(status));
                        return Err(error);
                    }
                }
            }
            observation.metrics.outcome = "complete";
            *retry = RetryClass::Never;
            let body = String::from_utf8(bytes).map_err(|_| "学习通响应编码不受支持")?;
            if let Err(error) = check_body(&body) {
                self.diagnostic(id, hop, method, if error.contains("本人验证") { "captcha" } else { "body_login" }, "body_check", Some(url), None, Some(status));
                return Err(error);
            }
            return Ok((body, response_time));
        }
        Err("学习通重定向次数过多".into())
    }
    // 校验地址，再附加查询参数并读取正文。
    async fn get(&self, raw: &str, params: &[(&str, &str)]) -> Result<String, String> { let mut url = checked_url(raw)?; url.query_pairs_mut().extend_pairs(params.iter().copied()); self.request(url, None).await }
    // 读取附带查询参数的页面，同时保留估算截止时间所需的响应时间基准。
    async fn get_timed(&self, raw: &str, params: &[(&str, &str)]) -> Result<(String, Option<ResponseTime>), String> { let mut url = checked_url(raw)?; url.query_pairs_mut().extend_pairs(params.iter().copied()); self.request_response(url, None, ReadScope::TimedList).await }
    // 串行读取账号主页，从服务端的用户编号和名称确认当前会话身份。
    pub async fn authenticate(&self) -> Result<(String, String), String> {
        let _round = self.round.lock().await;
        timeout(Duration::from_secs(180), async { let body = self.get(BASE, &[]).await?; let (key, label, _) = profile(&body)?; Ok((key, label)) }).await.map_err(|_| "学习通验证超时".to_string())?
    }
    // 在总时限内连续读取所选分类，全部完成后才返回快照。
    pub async fn snapshot(&self, categories: &[String], observer: Option<&crate::xxt_progress::Observer>) -> Result<XxtSnapshot, String> {
        let mut cursor = XxtFetchCursor::new(categories.to_vec())?;
        timeout(Duration::from_secs(900), async {
        loop {
            match self.read_batch(cursor, Duration::from_secs(240), observer).await? {
                XxtBatch::Pending(next, _) => { if let Some(error) = &next.transient_error { return Err(error.clone()); } cursor = next; }
                XxtBatch::Complete(snapshot) => return Ok(snapshot),
            }
        }
        }).await.map_err(|_| "学习通同步超过 15 分钟，现有数据未修改".to_string())?
    }
    // 在预算内从检查点继续读取，每次恢复先核对账号，按进度返回检查点或完整快照。
    pub async fn read_batch(&self, mut cursor: XxtFetchCursor, budget: Duration, observer: Option<&crate::xxt_progress::Observer>) -> Result<XxtBatch, XxtError> {
        let _round = self.round.lock().await;
        let mut checkpoint_ids = HashSet::new();
        for record in &cursor.records {
            if !checkpoint_ids.insert(format!("{}:{}",record.category,record.id)) { return Err("学习通检查点记录稳定ID重复".into()); }
        }
        if checkpoint_ids != cursor.seen { return Err("学习通检查点记录与稳定ID索引不一致".into()); }
        if let Some(observer)=observer { observer.update(|s| {s.stage="authenticating";s.courses_read=cursor.course_index;s.courses_total=if cursor.stage>0&&cursor.categories.iter().any(|c|c=="assignments"){Some(cursor.courses.len())}else{None};s.assignments_read=0;s.exams_read=0;s.notices_read=0;for record in &cursor.records {match record.category.as_str(){"assignments"=>s.assignments_read+=1,"exams"=>s.exams_read+=1,"notices"=>s.notices_read+=1,_=>{}}}s.notice_pages_read=cursor.notice_page;}); }
        let until = Instant::now() + budget.min(Duration::from_secs(240));
        cursor.transient_error = None;
        macro_rules! fetch {
            ($result:expr) => { match $result {
                Ok(body) => body,
                Err(error) if error == "学习通请求失败或超时" || error == "读取学习通响应失败" || error.starts_with("XXT_NETWORK:") => { cursor.transient_error = Some(error); return Ok(XxtBatch::Pending(cursor,Vec::new())); }
                Err(error) => return Err(error),
            } };
        }
        // 每次恢复读取都要核验账号；令牌只在本次调用中获取。
        if until.saturating_duration_since(Instant::now()) < Duration::from_secs(21) { return Ok(XxtBatch::Pending(cursor, Vec::new())); }
        let base = fetch!(self.get(BASE, &[]).await);
        let (account, label, fid) = profile(&base)?;
        if cursor.account_key.as_ref().is_some_and(|key| key != &account) { return Err("学习通账号已改变，已丢弃读取检查点".into()); }
        cursor.account_key = Some(account); cursor.account_label = label;
        loop {
            if until.saturating_duration_since(Instant::now()) < Duration::from_secs(21) { return Ok(XxtBatch::Pending(cursor, Vec::new())); }
            match cursor.stage {
                0 => {
                    if cursor.categories.iter().any(|c| c == "assignments") {
                        let fid = fid.as_deref().ok_or("作业：账号页缺少 fid")?;
                        if let Some(observer)=observer {observer.stage("courses");}
                        let page = fetch!(self.get("https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata", &[("courseType","1"),("courseFid",fid),("courseTeacherid","0"),("courseOrderBy","0")]).await);
                        cursor.courses = parse_courses(&page).map_err(|e| format!("作业：{e}"))?;
                        if let Some(observer)=observer {observer.update(|s|s.courses_total=Some(cursor.courses.len()));}
                    }
                    cursor.stage = 1;
                }
                1 => {
                    if cursor.course_index >= cursor.courses.len() { cursor.stage = 2; continue; }
                    if let Some(observer)=observer {observer.stage("assignments");}
                    let (cid,clazz,cpi,name) = cursor.courses[cursor.course_index].clone();
                    // 每次恢复重新读取列表和临时链接，检查点只保留作业编号与已解析的记录。
                    if until.saturating_duration_since(Instant::now()) < Duration::from_secs(42) { return Ok(XxtBatch::Pending(cursor, Vec::new())); }
                    let course = fetch!(self.get("https://mooc1.chaoxing.com/visit/stucoursemiddle", &[("courseid",&cid),("clazzid",&clazz),("cpi",&cpi),("ismooc2","1"),("v","2")]).await);
                    let work = hidden(&course,"workEnc").filter(|s| !s.is_empty()).ok_or("作业：缺少 workEnc")?;
                    let openc = hidden(&course,"openc").unwrap_or_default(); let enc = hidden(&course,"enc").unwrap_or_default();
                    let timestamp = chrono::Utc::now().timestamp_millis().to_string();
                    let (list, response_time) = fetch!(self.get_timed("https://mooc1.chaoxing.com/mooc2/work/list", &[("courseId",&cid),("classId",&clazz),("cpi",&cpi),("ut","s"),("openc",&openc),("enc",&work),("t",&timestamp),("stuenc",&enc),("isdisplaytable","2")]).await);
                    let items = parse_work(&list).map_err(|e| format!("作业：{e}"))?;
                    let ids: Vec<_> = items.iter().map(|item| item.id.clone()).collect();
                    if let Some(previous) = &cursor.work_ids { if previous != &ids { return Err("作业索引在分片间改变，请重新完整读取".into()); } } else { cursor.work_ids = Some(ids); }
                    if cursor.work_index > items.len() { return Err("作业读取检查点超出列表".into()); }
                    for item in items.iter().take(cursor.work_index) {
                        if !cursor.seen.contains(&format!("assignments:{cid}:{clazz}:{}",item.id)) { return Err("作业读取检查点缺少已读取记录".into()); }
                    }
                    let time = response_time.as_ref().ok_or("作业：缺少列表读取时间")?;
                    // 先按整门课程的列表圈定范围，再依次读取；不把临时链接放进快照。
                    let pending: Vec<_> = items.into_iter().skip(cursor.work_index)
                        .map(|item| item.plan(time)).collect();
                    for WorkPlan { item, mut start, mut due, mut due_estimate, load } in pending {
                        if load {
                            if until.saturating_duration_since(Instant::now()) < Duration::from_secs(21) {
                                return Ok(XxtBatch::Pending(cursor, Vec::new()));
                            }
                            let scope = ReadScope::Work { id: &item.id, course: &cid, class: &clazz };
                            let (html, _) = fetch!(self.request_response(item.link, None, scope).await);
                            if hidden(&html, "workId").is_some_and(|id| id != item.id) {
                                return Err("作业页面与列表编号不一致，已停止读取".into());
                            }
                            if let Some((from, to)) = work_time::page_range(&html, time.observed, due.as_deref()) {
                                start = Some(from);
                                due = Some(to);
                                due_estimate = None;
                            }
                        }
                        let date = due_estimate.as_ref().filter(|estimate|estimate.precision==EstimatePrecision::Day).map(|estimate|estimate.value.clone());
                        if let Some(estimate) = &due_estimate { if date.is_none() { due = Some(estimate.value.clone()); } }
                        let mut notes = format!("课程：{name}\n状态：{}", item.status);
                        if let Some(estimate) = &due_estimate { let _ = std::fmt::write(&mut notes,format_args!("\n预计截止：根据剩余时长推算；精度：{}；时间基准：{}",match estimate.precision { EstimatePrecision::Day=>"天",EstimatePrecision::Hour=>"小时",EstimatePrecision::Minute=>"分钟",EstimatePrecision::Second=>"秒" },match estimate.basis { EstimateBasis::Server=>"服务器",EstimateBasis::Local=>"本机接收时间" })); }
                        else if let Some(value) = &due { notes.push_str("\n截止："); notes.push_str(value); }
                        else { notes.push_str("\n截止未知：只读列表未提供可确认的完整日期"); }
                        if !item.time.is_empty() { notes.push_str("\n时间（读取时平台原文）："); notes.push_str(&item.time); }
                        let source_completed = submission_status(&item.status);
                        cursor.push(XxtRecord { id:format!("{cid}:{clazz}:{}",item.id),title:item.title,notes,due,date,due_estimate,start,category:"assignments".into(),url:BASE.into(),completed:source_completed==Some(true),source_completed,source_closed:false })?;
                        cursor.work_index += 1;
                        if let Some(observer)=observer {observer.update(|s|s.assignments_read+=1);}
                    }
                    cursor.course_index += 1; cursor.work_index = 0; cursor.work_ids = None;
                    if let Some(observer)=observer {observer.update(|s|s.courses_read=cursor.course_index);}
                }
                2 => {
                    if cursor.categories.iter().any(|c| c == "exams") {
                        if let Some(observer)=observer {observer.stage("exams");}
                        let body = fetch!(self.request(checked_url(crate::xxt_exam::EXAM_LIST)?,None).await);
                        for item in crate::xxt_exam::parse_exams(&body).map_err(|e| format!("考试：{e}"))? { cursor.push(item)?; if let Some(observer)=observer {observer.update(|s|s.exams_read+=1);} }
                    }
                    cursor.stage = 3;
                }
                3 => {
                    if !cursor.categories.iter().any(|c| c == "notices") { cursor.stage = 4; continue; }
                    if let Some(observer)=observer {observer.stage("notices");}
                    let body = fetch!(self.request(checked_url("https://notice.chaoxing.com/pc/notice/getNoticeList")?, Some(&[("type","0"),("notice_type","0"),("lastValue",&cursor.notice_cursor),("sort","0"),("folderUUID",""),("kw",""),("startTime",""),("endTime",""),("gKw",""),("gName",""),("year",""),("tag",""),("fidsCode",""),("filterSenderPuids",""),("filterTags","")])).await);
                    let continuation = cursor.notice_page > 0 && cursor.notice_page < 25
                        && !cursor.notice_cursor.is_empty() && cursor.notice_seen.len() == cursor.notice_page
                        && cursor.notice_seen.contains(&cursor.notice_cursor) && !cursor.notice_seen.contains("")
                        && cursor.records.iter().any(|record| record.category == "notices");
                    let (items,next,done) = parse_notices(&body, continuation).map_err(|e| format!("通知：{e}"))?;
                    for item in items { cursor.push(item)?; if let Some(observer)=observer {observer.update(|s|s.notices_read+=1);} }
                    cursor.notice_page += 1;
                    if let Some(observer)=observer {observer.update(|s|s.notice_pages_read=cursor.notice_page);}
                    if done { cursor.stage = 4; }
                    else {
                        if cursor.notice_page >= 25 || next.is_empty() || next == cursor.notice_cursor || !cursor.notice_seen.insert(next.clone()) { return Err("通知分页游标异常".into()); }
                        cursor.notice_cursor = next;
                    }
                }
                4 => return Ok(XxtBatch::Complete(XxtSnapshot { account_key:cursor.account_key.unwrap(), account_label:cursor.account_label, records:cursor.records })),
                _ => return Err("学习通读取检查点无效".into()),
            }
        }
    }
}
// 从课程列表提取课程、班级和访问编号及课程名称，只在页面明确提示时承认空列表。
fn parse_courses(body: &str) -> Result<Vec<(String,String,String,String)>,String> {
    let mut courses = Vec::new(); let mut seen = HashSet::new();
    for c in re!(r"stucoursemiddle\?courseid=(\d+)&(?:amp;)?clazzid=(\d+)&(?:amp;)?cpi=(\d+)").captures_iter(body) {
        let key = (c[1].to_string(),c[2].to_string(),c[3].to_string());
        if !seen.insert(key.clone()) { continue; }
        let start = c.get(0).unwrap().end();
        let segment = &body[start..];
        let name = capture!(segment, r#"course-name[^>]*title="([^"]+)"#).ok_or("课程名称布局已变化")?;
        courses.push((key.0,key.1,key.2,name));
        if courses.len()>60 { return Err("课程超过 60 门安全上限".into()); }
    }
    if courses.is_empty() && !(body.contains("暂无课程") || body.contains("没有课程")) { return Err("课程列表布局未知，不能认定为空".into()); }
    Ok(courses)
}
struct WorkItem { id: String, title: String, status: String, time: String, link: Url }

struct WorkPlan {
    item: WorkItem,
    start: Option<String>,
    due: Option<String>,
    due_estimate: Option<DueEstimate>,
    load: bool,
}

impl WorkItem {
    fn plan(self, time: &ResponseTime) -> WorkPlan {
        let (start, due) = match work_time::list_range(&self.time) {
            Some((from, to)) => (Some(from), Some(to)),
            None => (None, deadline(&self.time)),
        };
        let due_estimate = if due.is_none() { estimate_remaining(&self.time, time) } else { None };
        let open = due.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|end| end > time.observed)
            || due_estimate.as_ref().is_some_and(|e| e.remaining.bytes().any(|b| matches!(b, b'1'..=b'9')));
        let load = start.is_none() && open && !self.time.contains("已截止")
            && submission_status(&self.status) == Some(false) && !self.status.contains("截止")
            && self.link.host_str().is_some_and(|host| WORK_HOSTS.contains(&host));
        WorkPlan { item: self, start, due, due_estimate, load }
    }
}

// 校验列表里的作业索引链接，并从中提取唯一且非空的作业编号。
fn work_identity(raw: &str) -> Result<(String, Url), String> {
    let url = Url::parse(raw).map_err(|_| "作业链接格式无效")?;
    if !chaoxing_https(&url) || !matches!(url.path(), "/mooc-ans/mooc2/work/task" | "/mooc2/work/task") {
        return Err("作业索引链接非可信只读列表数据".into());
    }
    let mut ids = url.query_pairs().filter(|(key, _)| key == "workId" || key == "workid");
    let id = ids.next().map(|(_, value)| value.into_owned()).filter(|id| !id.trim().is_empty()).ok_or("作业链接缺少稳定 workId")?;
    if ids.next().is_some() { return Err("作业链接稳定 workId 不唯一".into()); }
    Ok((id, url))
}
// 从作业列表提取稳定标识、标题、状态和时间原文，校验条目与总数是否完整。
fn parse_work(body: &str) -> Result<Vec<WorkItem>,String> {
    static CLICK: LazyLock<scraper::Selector> = LazyLock::new(|| scraper::Selector::parse("[onclick]").unwrap());
    static TITLE: LazyLock<scraper::Selector> = LazyLock::new(|| scraper::Selector::parse(".overHidden2").unwrap());
    static STATUS: LazyLock<scraper::Selector> = LazyLock::new(|| scraper::Selector::parse(".status").unwrap());
    static TIME: LazyLock<scraper::Selector> = LazyLock::new(|| scraper::Selector::parse(".time").unwrap());
    let document = scraper::Html::parse_document(body);
    let mut items = Vec::new(); let mut seen = HashSet::new();
    for element in document.select(&CLICK).filter(|element| element.value().attr("onclick").is_some_and(|value| value.contains("goTask"))) {
        if element.value().name() != "li" || !re!(r"^\s*goTask\s*\(\s*this\s*\)\s*;?\s*$").is_match(element.value().attr("onclick").unwrap()) { return Err("作业列表未完整解析".into()); }
        let raw = element.value().attr("data").ok_or("作业列表缺少索引链接")?;
        let (id, link) = if raw.starts_with("https://") {
            work_identity(raw)?
        } else {
            let decoded = percent_encoding::percent_decode_str(raw).decode_utf8().map_err(|_| "作业链接编码无效")?;
            work_identity(&decoded)?
        };
        if !seen.insert(id.clone()) { return Err("作业索引稳定ID重复".into()); }
        // 读取当前作业中指定字段的唯一非空文本。
        let field = |selector: &scraper::Selector| -> Result<String, String> {
            let mut matches = element.select(selector);
            let value = matches.next().ok_or("作业列表字段缺失")?.text().collect::<String>().trim().to_owned();
            if value.is_empty() || matches.next().is_some() { return Err("作业列表字段不完整或重复".into()); }
            Ok(value)
        };
        let title = field(&TITLE)?; let status = field(&STATUS)?;
        let mut times = element.select(&TIME);
        let time = times.next().map(|value| value.text().collect::<String>().trim().to_owned()).unwrap_or_default();
        if times.next().is_some() { return Err("作业列表时间字段重复".into()); }
        items.push(WorkItem { id, title, status, time, link });
        if items.len()>200 { return Err("单课作业超过 200 安全上限".into()); }
    }
    let total = re!(r"<span>(\d+)/(\d+)</span>\s*</div>\s*</div>").captures(body).and_then(|c| c[2].parse::<usize>().ok());
    if total.is_some_and(|n| n != items.len()) { return Err("作业列表未完整解析".into()); }
    if items.is_empty() && total != Some(0) && !(body.contains("暂无作业") || body.contains("没有作业")) { return Err("作业列表布局未知，不能认定为空".into()); }
    Ok(items)
}
// 将通知响应中可作分页游标的字符串或无符号整数统一为字符串。
fn scalar(v: &Value) -> Option<String> { v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())) }
// 只将 JSON 布尔值和整数 0、1 识别为有效标志。
fn flag(value: Option<&Value>) -> Option<bool> {
    match value? { Value::Bool(v) => Some(*v), Value::Number(n) if n.as_u64() == Some(0) => Some(false), Value::Number(n) if n.as_u64() == Some(1) => Some(true), _ => None }
}
// 解析一页通知、下一页游标和结束状态，仅在有效续页中接受约定的精简终止响应。
fn parse_notices(body: &str, continuation: bool) -> Result<(Vec<XxtRecord>,String,bool),String> {
    let j: Value = serde_json::from_str(body).map_err(|_| "通知响应不是预期 JSON")?;
    if flag(j.get("status")) != Some(true) { return Err("通知接口返回失败或登录过期".into()); }
    // 只有所有分页读取完毕后，此端点才会返回仅含 {"status":true} 的响应。
    // 初始页或页状态未知时，这种响应无效；其他缺少数据的响应也无效。
    if continuation && j.as_object().is_some_and(|object| object.len() == 1 && object.get("status") == Some(&Value::Bool(true))) {
        return Ok((Vec::new(), String::new(), true));
    }
    let data = j.get("notices").ok_or("通知响应缺少 notices")?;
    let list = data.get("list").and_then(Value::as_array).ok_or("通知响应缺少 list")?;
    if list.len()>100 { return Err("通知单页超过安全上限".into()); }
    let mut items = Vec::new();
    for it in list {
        // 主要参考的 assistant/watcher.py 中，_scan_notices 使用 uuid，而不是 `id` 字段。
        let id = it.get("uuid").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or("通知缺少稳定 uuid")?.to_owned();
        let title = it.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or("通知缺少标题")?;
        let content = it.get("content").and_then(Value::as_str).ok_or("通知缺少 content")?;
        items.push(XxtRecord { id, title: plain(title), notes: plain(content), due: None, date:None, due_estimate:None, start:None, category: "notices".into(), url: "https://notice.chaoxing.com/pc/notice/".into(), completed: false, source_completed:None, source_closed:false });
    }
    let next = data.get("lastGetId").and_then(scalar).unwrap_or_default();
    let done = list.is_empty() || flag(data.get("lastPage")).ok_or("通知 lastPage 类型未知")?;
    Ok((items,next,done))
}

#[cfg(test)]
mod tests {
    use super::*;
    // 验证取消后诊断仍有已收字节数和状态，但没有账号参数或敏感值。
    #[test]
    fn cancelled_body_retains_partial_progress_without_payload() {
        let root = tempfile::tempdir().unwrap();
        let log = crate::xxt_diagnostics::XxtDiagnostics::new(root.path());
        let url = Url::parse("https://i.chaoxing.com/base?account=private-secret").unwrap();
        {
            let _pending = BodyObservation { log: Some(&log), id: 1, hop: 0, method: "GET", url: &url, status: 200, started: Instant::now(), metrics: crate::xxt_diagnostics::BodyMetrics { version: "http11", framing: "content_length", expected_bytes: Some(100), received_bytes: 17, elapsed_ms: 0, headers_ms: 2, last_progress_ms: 2, chunk_count: 1, max_idle_ms: 0, outcome: "cancelled" } };
        }
        let text = std::fs::read_to_string(root.path().join("logs/xxt-diagnostics.jsonl")).unwrap();
        assert!(!text.contains("private-secret"));
        assert!(!text.contains("account"));
        let event: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(event["body"]["received_bytes"], 17);
        assert_eq!(event["body"]["expected_bytes"], 100);
        assert_eq!(event["body"]["outcome"], "cancelled");
        assert_eq!(event["status"], 200);
    }
    // 验证正文未收齐时，传输超时、连接提前结束或外部时限都不会将半截正文交给解析器。
    #[tokio::test]
    async fn partial_body_timeout_eof_and_budget_never_reach_parser() {
        use std::{io::{Read, Write}, net::TcpListener, thread};
        for outcome in ["timeout", "eof", "budget"] {
            let generated = rcgen::generate_simple_self_signed(vec!["i.chaoxing.com".into()]).unwrap();
            let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
            let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
                .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = thread::spawn(move || {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(config)).unwrap(), socket);
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); }
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nvar uid = '123';").unwrap();
                stream.flush().unwrap();
                if outcome != "eof" { thread::sleep(Duration::from_millis(700)); }
            });
            let root = tempfile::tempdir().unwrap();
            let mut client = XxtClient::new(vec![]).unwrap().with_diagnostics(Arc::new(crate::xxt_diagnostics::XxtDiagnostics::new(root.path())));
            client.client = reqwest::Client::builder().no_proxy().add_root_certificate(certificate)
                .resolve("i.chaoxing.com", address).redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_millis(400)).build().unwrap();
            let mut url = checked_url(BASE).unwrap();
            let mut hop = 0;
            let mut retry = RetryClass::Never;
            let read = client.request_inner(&client.client, &mut url, None, 1, &mut hop, ReadScope::List, &mut retry);
            if outcome == "budget" {
                assert!(timeout(Duration::from_millis(200), read).await.is_err());
            } else {
                assert_eq!(read.await.err().unwrap(), "读取学习通响应失败");
            }
            assert!(retry == RetryClass::PartialGetBody);
            server.join().unwrap();
            let text = std::fs::read_to_string(root.path().join("logs/xxt-diagnostics.jsonl")).unwrap();
            let events: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
            let body = &events.iter().find(|event| event["kind"] == "body").unwrap()["body"];
            assert_eq!(body["received_bytes"], 16);
            assert_eq!(body["expected_bytes"], 100);
            assert_eq!(body["version"], "http11");
            assert_eq!(body["framing"], "content_length");
            assert!(body["chunk_count"].as_u64().unwrap() > 0);
            assert!(body["last_progress_ms"].as_u64().unwrap() <= body["elapsed_ms"].as_u64().unwrap());
            if outcome != "eof" { assert!(body["max_idle_ms"].as_u64().unwrap() >= 100); }
            if outcome == "timeout" { assert_eq!(body["outcome"], "timeout"); }
            else if outcome == "budget" { assert_eq!(body["outcome"], "cancelled"); }
            else { assert!(["transport_error", "framing_or_decode_error"].contains(&body["outcome"].as_str().unwrap())); }
            assert!(!text.contains("var uid"));
        }
    }
    // 验证只有符合条件的部分 GET 响应会用新连接重试一次，其余失败不重试。
    #[tokio::test]
    async fn fresh_connection_retry_is_partial_get_only_and_once() {
        use std::{io::{Read, Write}, net::TcpListener, thread};
        for case in ["recover", "twice", "post", "empty", "headers", "created", "status", "challenge", "partial_challenge", "encoding", "oversize", "redirect", "identity_redirect"] {
            let generated = rcgen::generate_simple_self_signed(vec!["i.chaoxing.com".into()]).unwrap();
            let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
            let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
            let config = Arc::new(rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
                .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap());
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = thread::spawn(move || {
                let count = if matches!(case, "recover" | "twice") { 2 } else { 1 };
                for attempt in 0..count {
                    let (socket, _) = listener.accept().unwrap();
                    socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), socket);
                    let mut request = Vec::new();
                    let mut byte = [0];
                    while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); }
                    let response: &[u8] = match case {
                        "headers" => b"",
                        "created" => b"HTTP/1.1 201 Created\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial",
                        "status" => b"HTTP/1.1 403 Forbidden\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial",
                        "empty" => b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n",
                        "challenge" => b"HTTP/1.1 200 OK\r\nContent-Length: 26\r\nConnection: close\r\n\r\n<html>antispiderShowVerify",
                        "partial_challenge" => b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n<html>antispiderShowVerify",
                        "encoding" => b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\n\xff",
                        "oversize" => b"HTTP/1.1 200 OK\r\nContent-Length: 4194305\r\nConnection: close\r\n\r\npartial",
                        "redirect" => b"HTTP/1.1 302 Found\r\nLocation: https://evil.test/base\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        "identity_redirect" => b"HTTP/1.1 302 Found\r\nLocation: /mooc2/work/list\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        "recover" if attempt == 1 => b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nvar uid = '123';",
                        _ => b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nvar uid = '123';",
                    };
                    stream.write_all(response).unwrap();
                    stream.flush().unwrap();
                }
                count
            });
            let root = tempfile::tempdir().unwrap();
            let mut client = XxtClient::new(vec![]).unwrap().with_diagnostics(Arc::new(crate::xxt_diagnostics::XxtDiagnostics::new(root.path())));
            // 构造连接到同一个本地测试服务的客户端，供初次请求和重试分别使用。
            let build = || reqwest::Client::builder().no_proxy().add_root_certificate(certificate.clone())
                .resolve("i.chaoxing.com", address).redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(2)).build().unwrap();
            client.client = build();
            client.fresh_transport = Some(build());
            let form = [("irrelevant", "fixture")];
            let result = client.request(checked_url(BASE).unwrap(), if case == "post" { Some(&form) } else { None }).await;
            if case == "recover" { assert_eq!(profile(&result.unwrap()).unwrap().0, "123"); }
            else { assert!(result.is_err(), "{case}"); }
            let expected = if matches!(case, "recover" | "twice") { 2 } else { 1 };
            assert_eq!(server.join().unwrap(), expected);
            let text = std::fs::read_to_string(root.path().join("logs/xxt-diagnostics.jsonl")).unwrap();
            let events: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
            assert_eq!(events.iter().filter(|event| event["kind"] == "retry").count(), expected - 1, "{case}");
            assert_eq!(events.iter().filter(|event| event["kind"] == "start").count(), expected, "{case}");
        }
    }
    // 验证只读允许列表拒绝不合规的协议、主机、端口、凭据和作答详情地址。
    #[test] fn exact_https_allowlist() { for u in ["http://mooc1.chaoxing.com/work/task", "https://mooc1.chaoxing.com.evil.test/", "https://evil.test/", "https://user@mooc1.chaoxing.com/", "https://mooc1.chaoxing.com:444/", "https://mooc1.chaoxing.com/mooc-ans/mooc2/work/task?workId=1", "https://mooc1.chaoxing.com/mooc-ans/mooc2/work/dowork?workId=1"] { assert!(checked_url(u).is_err()); } }
    #[test]
    fn business_nodes_do_not_inherit_identity_or_action_access() {
        for host in ["chaoxing.com", "mooc1-2.chaoxing.com", "A.B.Chaoxing.COM"] {
            let origin = format!("https://{host}");
            assert!(checked_url(&format!("{origin}/mooc2/work/list")).is_ok());
            let task = format!("{origin}/mooc2/work/task?workId=42");
            assert_eq!(work_identity(&task).unwrap().0, "42");
            assert!(checked_url(&task).is_err());
            for path in ["/base", "/login", "/fanyalogin", "/work/submit"] {
                assert!(checked_url(&format!("{origin}{path}")).is_err());
            }
        }
        for host in ["fakechaoxing.com", "chaoxing.com.example.org", ".chaoxing.com", "a..chaoxing.com", "user@node.chaoxing.com", "node.chaoxing.com:444"] {
            assert!(checked_url(&format!("https://{host}/mooc2/work/list")).is_err(), "{host}");
            assert!(work_identity(&format!("https://{host}/mooc2/work/task?workId=42")).is_err(), "{host}");
        }
    }
    // 课程入口允许跨业务节点和查询参数，但路径必须精确匹配。
    #[test]
    fn course_landing_is_exact() {
        let landing = "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu";
        assert!(checked_url(landing).is_ok());
        assert!(checked_url("https://mooc1.chaoxing.com/mooc2-ans/mycourse/stu").is_ok());
        assert!(checked_url(&format!("{landing}?courseid=1&enc=private")).is_ok());
        for url in [
            "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stuattack",
            "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu/",
            "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu/answer",
            "https://mooc2-ans.chaoxing.com/login",
            "https://mooc2-ans.chaoxing.com/antispiderShowVerify.ac",
            "https://fakechaoxing.com/mooc2-ans/mycourse/stu",
            "https://evil.test/mooc2-ans/mycourse/stu",
            "http://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu",
            "https://mooc2-ans.chaoxing.com:444/mooc2-ans/mycourse/stu",
            "https://user:password@mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu",
        ] { assert!(checked_url(url).is_err(), "{url}"); }
    }
    // 验证兼容处理仅适用于同一只读端点的降级重定向，并保留原有查询参数。
    #[test]
    fn downgrade_upgrade_is_same_endpoint_only() {
        let current = checked_url(BASE).unwrap();
        let target = Url::parse("http://i.chaoxing.com:80/base?token=a%2Fb%26c&token=second#private").unwrap();
        assert_eq!(upgrade_same_endpoint(&current, &target).unwrap().as_str(), "https://i.chaoxing.com/base?token=a%2Fb%26c&token=second#private");
        for raw in [
            "http://evil.test/base", "http://mooc1.chaoxing.com/base",
            "http://i.chaoxing.com/base/", "http://i.chaoxing.com/other",
            "http://user@i.chaoxing.com/base", "http://user:password@i.chaoxing.com/base",
            "http://i.chaoxing.com:443/base", "http://i.chaoxing.com:8080/base",
            "https://i.chaoxing.com/base",
        ] {
            let target = Url::parse(raw).unwrap();
            assert!(upgrade_same_endpoint(&current, &target).is_none(), "{raw}");
        }
        assert!(upgrade_same_endpoint(&Url::parse("http://i.chaoxing.com/base").unwrap(), &target).is_none());
        assert!(upgrade_same_endpoint(&Url::parse("https://i.chaoxing.com/other").unwrap(), &target).is_none());
    }
    // 验证连接失败单独分类，不误报会话过期，也不会推进已有读取检查点。
    #[tokio::test]
    async fn connect_failure_preserves_checkpoint_and_is_not_auth_expired() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let mut client = XxtClient::new(vec![]).unwrap();
        client.client = reqwest::Client::builder().no_proxy()
            .resolve("i.chaoxing.com", address).cookie_provider(client.jar.clone())
            .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build().unwrap();
        let expected = "XXT_NETWORK: 学习通连接失败，请检查网络或代理后重试";
        let error = client.authenticate().await.unwrap_err();
        assert_eq!(error, expected);
        assert!(!crate::xxt_auth::is_auth_expired(&error));
        let mut cursor = XxtFetchCursor::new(vec!["notices".into()]).unwrap();
        cursor.account_key = Some("123".into());
        cursor.stage = 3;
        cursor.notice_page = 1;
        cursor.notice_cursor = "synthetic-page-one".into();
        cursor.notice_seen.insert(cursor.notice_cursor.clone());
        let checkpoint = serde_json::to_value(&cursor).unwrap();
        *client.last_request.lock().await = None;
        match client.read_batch(cursor, Duration::from_secs(60), None).await.unwrap() {
            XxtBatch::Pending(mut next, records) => {
                assert_eq!(next.transient_error.as_deref(), Some(expected));
                assert!(records.is_empty());
                next.transient_error = None;
                assert_eq!(serde_json::to_value(&next).unwrap(), checkpoint);
            }
            XxtBatch::Complete(_) => panic!("connection failure must preserve a pending checkpoint"),
        }
    }
    // 验证账号核验区分 HTTP 错误且不重试，也不会用 Cookie 里的编号代替页面身份。
    #[tokio::test]
    async fn authenticate_classifies_http_failures_without_retry_or_uid_fallback() {
        use std::{io::{Read, Write}, net::TcpListener, sync::atomic::{AtomicBool, AtomicUsize, Ordering}, thread};
        let generated = rcgen::generate_simple_self_signed(vec!["i.chaoxing.com".into()]).unwrap();
        let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = Arc::new(rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let status = Arc::new(AtomicUsize::new(500));
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let server_status = status.clone();
        let server_requests = requests.clone();
        let server_stop = stop.clone();
        let server = thread::spawn(move || {
            while !server_stop.load(Ordering::SeqCst) {
                let socket = match listener.accept() {
                    Ok((socket, _)) => socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => { thread::sleep(Duration::from_millis(2)); continue; }
                    Err(error) => panic!("local TLS accept failed: {error}"),
                };
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                socket.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), socket);
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); assert!(request.len() < 32768); }
                server_requests.fetch_add(1, Ordering::SeqCst);
                let status = server_status.load(Ordering::SeqCst);
                let (status, body) = match status {
                    200 => (200, "var uid = '123';"),
                    201 => (200, "用户主页"),
                    status => (status, "private-response-body 密码错误 passport2.chaoxing.com/login"),
                };
                write!(stream, "HTTP/1.1 {status} Response\r\nContent-Length: {}\r\nSet-Cookie: _uid=999; Path=/; Secure\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                stream.flush().unwrap();
            }
        });
        let mut client = XxtClient::new(vec![]).unwrap();
        client.client = reqwest::Client::builder().no_proxy().add_root_certificate(certificate)
            .resolve("i.chaoxing.com", address).cookie_provider(client.jar.clone())
            .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build().unwrap();
        let mut results = Vec::new();
        for code in [500, 502, 503, 429, 401, 403, 404, 200, 201] {
            status.store(code, Ordering::SeqCst);
            // 请求间隔与状态归类无关。
            *client.last_request.lock().await = None;
            let before = requests.load(Ordering::SeqCst);
            let result = client.authenticate().await;
            results.push((code, result, requests.load(Ordering::SeqCst) - before));
        }
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
        for (code, result, count) in results {
            assert_eq!(count, 1, "HTTP {code} must not retry");
            if code == 200 { assert_eq!(result.unwrap().0, "123"); continue; }
            if code == 201 { assert!(result.is_err(), "cookie UID must not establish identity"); continue; }
            let error = result.unwrap_err();
            let expected = match code {
                500..=599 => format!("XXT_HTTP_SERVER: 学习通服务器异常（HTTP {code}），不是密码错误，请稍后重试"),
                429 => format!("XXT_HTTP_RATE_LIMIT: 学习通请求过于频繁（HTTP {code}），请稍后重试"),
                401 | 403 => format!("XXT_HTTP_ACCESS: 学习通访问受限（HTTP {code}），请通过官方 App 检查访问权限后重试"),
                _ => format!("XXT_HTTP_REJECTED: 学习通服务器拒绝请求（HTTP {code}）"),
            };
            assert_eq!(error, expected);
            assert!(!crate::xxt_auth::is_auth_expired(&error));
        }
    }
    // 验证账号页的同端点重定向始终通过 TLS 访问、保留查询和会话，且循环有上限。
    #[tokio::test]
    async fn base_downgrade_uses_tls_preserves_query_cookies_and_bounds_loops() {
        use std::{io::{Read, Write}, net::TcpListener, thread};
        let generated = rcgen::generate_simple_self_signed(vec!["i.chaoxing.com".into()]).unwrap();
        let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let config = Arc::new(config);
            let mut requests = Vec::new();
            for hop in 0..8 {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                socket.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), socket);
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); assert!(request.len() < 32768); }
                requests.push(String::from_utf8(request).unwrap());
                if hop == 1 {
                    let body = "var uid = '123';";
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                } else {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://i.chaoxing.com:80/base?token=a%2Fb%26c&token=second#private-fragment\r\nSet-Cookie: bridge=private-cookie; Path=/; Secure\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                }
                stream.flush().unwrap();
            }
            requests
        });
        let root = tempfile::tempdir().unwrap();
        let mut client = XxtClient::new(vec![]).unwrap().with_diagnostics(Arc::new(crate::xxt_diagnostics::XxtDiagnostics::new(root.path())));
        client.client = reqwest::Client::builder().no_proxy().add_root_certificate(certificate)
            .resolve("i.chaoxing.com", address).cookie_provider(client.jar.clone())
            .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build().unwrap();
        assert_eq!(client.request(Url::parse("http://i.chaoxing.com/base").unwrap(), None).await.unwrap_err(), "学习通重定向到非授权地址，已停止读取");
        assert_eq!(client.authenticate().await.unwrap().0, "123");
        assert_eq!(client.authenticate().await.unwrap_err(), "学习通重定向次数过多");
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 8);
        assert!(requests[0].starts_with("GET /base? HTTP/1.1\r\n"));
        assert!(requests[1].starts_with("GET /base?token=a%2Fb%26c&token=second HTTP/1.1\r\n"));
        assert!(requests[1].to_ascii_lowercase().contains("\r\ncookie: bridge=private-cookie\r\n"));
        assert!(client.session_cookies().unwrap().iter().any(|cookie| cookie.name == "bridge" && cookie.value == "private-cookie" && cookie.secure));
        let text = std::fs::read_to_string(root.path().join("logs/xxt-diagnostics.jsonl")).unwrap();
        for secret in ["token", "a%2Fb", "second", "private-fragment", "private-cookie"] { assert!(!text.contains(secret), "{secret}"); }
        let events: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let downgrade = events.iter().find(|event| event["kind"] == "redirect").unwrap();
        assert_eq!(downgrade["source"]["scheme"], "https");
        assert_eq!(downgrade["target"]["scheme"], "http");
        assert_eq!(downgrade["target"]["path"], "/base");
        let upgrade = events.iter().find(|event| event["kind"] == "redirect_upgrade").unwrap();
        assert_eq!(upgrade["source"]["scheme"], "http");
        assert_eq!(upgrade["target"]["scheme"], "https");
        assert_eq!(upgrade["target"]["port"], 443);
        assert_eq!(upgrade["request_id"], downgrade["request_id"]);
    }
    // 验证允许的课程入口跳转能取到列表参数，且后续请求遵守返回 Cookie 的适用范围。
    #[tokio::test]
    async fn course_landing_https_redirect_reads_tokens_and_preserves_response_cookies() {
        use std::{io::{Read, Write}, net::TcpListener, thread};
        let generated = rcgen::generate_simple_self_signed(vec!["mooc1.chaoxing.com".into(), "mooc2-ans.chaoxing.com".into(), "new.chaoxing.com".into()]).unwrap();
        let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let landing = "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu";
        let body = r#"<input id="workEnc" value="work&amp;token"><input id="openc" value="open-token"><input id="enc" value="enc-token">"#;
        let server = thread::spawn(move || {
            let config = Arc::new(config);
            let mut requests = Vec::new();
            for hop in 0..4 {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                socket.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut stream = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), socket);
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); assert!(request.len() < 32768); }
                requests.push(String::from_utf8(request).unwrap());
                if hop == 0 {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: https://new.chaoxing.com/mooc2-ans/mycourse/stu\r\nSet-Cookie: bridge=redirect-cookie; Domain=chaoxing.com; Path=/; Secure\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else if hop == 1 {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: {landing}?courseid=1\r\nSet-Cookie: bridge=untrusted; Domain=chaoxing.com; Path=/; Secure\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    write!(stream, "HTTP/1.1 200 OK\r\nSet-Cookie: landing=page-cookie; Path=/mooc2-ans/mycourse; Secure\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                }
                stream.flush().unwrap();
            }
            requests
        });
        let mut client = XxtClient::new(vec![]).unwrap();
        // 测试只改变 DNS 和连接路由；HTTPS 请求使用的主机名、Cookie 匹配、
        // 证书校验和生产环境的逐跳校验均保持不变。
        client.client = read_transport(&client.jar).no_proxy().add_root_certificate(certificate)
            .resolve("mooc1.chaoxing.com", address).resolve("mooc2-ans.chaoxing.com", address)
            .resolve("new.chaoxing.com", address)
            .timeout(Duration::from_secs(5)).build().unwrap();
        let page = client.get("https://mooc1.chaoxing.com/visit/stucoursemiddle", &[("courseid", "1")]).await.unwrap();
        assert_eq!(hidden(&page, "workEnc").as_deref(), Some("work&token"));
        assert_eq!(hidden(&page, "openc").as_deref(), Some("open-token"));
        assert_eq!(hidden(&page, "enc").as_deref(), Some("enc-token"));
        client.get(landing, &[]).await.unwrap();
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /visit/stucoursemiddle?courseid=1 HTTP/1.1\r\n"));
        assert!(!requests[0].to_ascii_lowercase().contains("\r\ncookie:"));
        assert!(requests[1].to_ascii_lowercase().contains("\r\nhost: new.chaoxing.com\r\n"));
        assert!(!requests[1].to_ascii_lowercase().contains("\r\ncookie:"));
        assert!(requests[2].starts_with("GET /mooc2-ans/mycourse/stu?courseid=1 HTTP/1.1\r\n"));
        assert!(requests[2].to_ascii_lowercase().contains("\r\nhost: mooc2-ans.chaoxing.com\r\n"));
        // 从测试服务收到的请求中提取 Cookie 头，供会话发送范围断言使用。
        let cookie_header = |request: &str| request.lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("cookie")).map(|(_, value)| value.trim().to_owned())).unwrap();
        assert_eq!(cookie_header(&requests[2]), "bridge=redirect-cookie");
        let cookies = cookie_header(&requests[3]);
        assert!(cookies.split("; ").any(|cookie| cookie == "bridge=redirect-cookie"));
        assert!(cookies.split("; ").any(|cookie| cookie == "landing=page-cookie"));
    }
    // 验证账号页缺少用户编号时无法确认身份，账号名称中的实体可以解码。
    #[test] fn account_requires_server_uid() { assert!(profile("用户主页").is_err()); assert_eq!(profile("var uid = '123'; var fid = '456'; aria-label=\"账号：A&amp;B\"").unwrap(),("123".into(),"A&B".into(),Some("456".into()))); }
    // 验证作业列表解码索引和标题，并区分明确空列表与未知布局。
    #[test] fn upstream_work_contract_decodes_link() { let b = r#"<li onkeydown="key()" tabindex="0" onclick="goTask(this);" data="https%3A%2F%2Fmooc1.chaoxing.com%2Fmooc-ans%2Fmooc2%2Fwork%2Ftask%3FworkId%3D1%26userId%3D2"><p class="overHidden2 fl">A&amp;B</p><p class="status fl">待完成</p></li>"#; let v = parse_work(b).unwrap(); assert_eq!(v[0].title,"A&B"); assert_eq!(v[0].id,"1"); assert!(parse_work("<html>changed</html>").is_err()); assert!(parse_work("暂无作业").unwrap().is_empty()); }
    // 验证非授权重定向不被访问，日志仍能关联该跳转且不保留目标中的秘密。
    #[tokio::test]
    async fn diagnostic_redirect_records_safe_target_without_following() {
        use std::{io::{Read, Write}, net::TcpListener, thread};
        let generated = rcgen::generate_simple_self_signed(vec!["mooc1.chaoxing.com".into()]).unwrap();
        let certificate = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
        let source = TcpListener::bind("127.0.0.1:0").unwrap();
        let destination = TcpListener::bind("127.0.0.1:0").unwrap();
        destination.set_nonblocking(true).unwrap();
        let origin = Url::parse("https://mooc1.chaoxing.com/visit/stucoursemiddle").unwrap();
        let source_address = source.local_addr().unwrap();
        let location = format!("https://account:password@localhost:{}/login/private-token/123?token=secret#secret", destination.local_addr().unwrap().port());
        let server = thread::spawn(move || {
            let (socket, _) = source.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            socket.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            let connection = rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") { stream.read_exact(&mut byte).unwrap(); request.push(byte[0]); assert!(request.len() < 32768); }
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            stream.flush().unwrap();
        });
        let root = tempfile::tempdir().unwrap();
        let mut client = XxtClient::new(vec![]).unwrap().with_diagnostics(Arc::new(crate::xxt_diagnostics::XxtDiagnostics::new(root.path())));
        client.client = reqwest::Client::builder().no_proxy().add_root_certificate(certificate).resolve("mooc1.chaoxing.com", source_address).redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build().unwrap();
        let error = client.request(origin, None).await.unwrap_err();
        assert_eq!(error, "学习通重定向到非授权地址，已停止读取");
        assert!(!crate::xxt_auth::is_auth_expired(&error));
        server.join().unwrap();
        assert!(matches!(destination.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock));
        let text = std::fs::read_to_string(root.path().join("logs/xxt-diagnostics.jsonl")).unwrap();
        for secret in ["account", "password", "private-token", "secret", "?token", "#"] { assert!(!text.contains(secret)); }
        let events: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let redirect = events.iter().find(|event| event["kind"] == "redirect").unwrap();
        assert_eq!(redirect["source"]["path"], "/visit/stucoursemiddle");
        assert_eq!(redirect["target"]["path"], "/login/<redacted>/<redacted>");
        assert_eq!(redirect["status"], 302);
        assert!(events.iter().any(|event| event["kind"] == "allowlist_rejected"));
        assert_eq!(events.iter().filter(|event| event["kind"] == "start").count(), 1);
        assert!(events.iter().all(|event| event["request_id"] == redirect["request_id"]));
    }
    // 验证已知的通知响应可提取 UUID 和纯文本，初始页不能缺少通知数据。
    #[test] fn upstream_notice_envelope() { let (v,_,done) = parse_notices(r#"{"status":true,"notices":{"list":[{"uuid":"notice-42","title":"公告","content":"<p>A&amp;B</p>"}],"lastGetId":"42","lastPage":true}}"#, false).unwrap(); assert!(done); assert_eq!(v[0].id,"notice-42"); assert_eq!(v[0].notes,"A&B"); assert!(parse_notices(r#"{"status":true}"#, false).is_err()); assert!(parse_notices(r#"{"status":false}"#, false).is_err()); }
    // 验证验证页面会阻止读取，同时只有明确的空课程提示才会被当作空列表。
    #[test] fn fail_closed_and_no_guessed_dates() { assert!(check_body("9010 验证码").is_err()); assert!(check_body("<html>用户登录</html>").is_ok()); assert!(parse_courses("<html>changed</html>").is_err()); assert!(parse_courses("暂无课程").unwrap().is_empty()); }
    // 验证登录表单才表示会话过期，权限不足和本人验证需要分别处理。
    #[test]
    fn expired_only_for_real_login_not_permission_or_challenge() {
        let login = r#"<html><form action="https://passport2.chaoxing.com/fanyalogin"><input name="uname"></form></html>"#;
        assert!(crate::xxt_auth::is_auth_expired(&check_body(login).unwrap_err()));
        for body in ["<html>没有此页面访问权限</html>", "<html>antispiderShowVerify 验证码</html>"] {
            assert!(!crate::xxt_auth::is_auth_expired(&check_body(body).unwrap_err()));
        }
    }
    // 验证截止时间必须包含明确年份且日期有效，缺年或无效日期不被采用。
    #[test] fn deadline_requires_explicit_year() {
        assert_eq!(deadline("作答时间: 06-21 18:51 至 07-01 18:51"), None);
        assert_eq!(deadline("作答时间: 2026-06-21 18:51 至 2026-07-01 18:51").as_deref(), Some("2026-07-01T18:51:00+08:00"));
        assert_eq!(deadline("作答时间: 2026-06-21 18:51 至 2026-02-30 18:51"), None);
    }
    // 验证下载、提交、验证及根路径都不属于只读端点。
    #[test] fn read_paths_only() {
        for path in ["/coursedata/downloadData", "/work/submit", "/antispiderShowVerify.ac", "/"] {
            assert!(checked_url(&format!("https://mooc1.chaoxing.com{path}")).is_err());
        }
    }
    // 验证普通通知和说明中的验证码文字不会被误判为挑战页面。
    #[test] fn ordinary_notice_text_is_not_a_challenge() {
        assert!(check_body(r#"{"status":true,"notices":{"list":[{"id":9010,"title":"验证码通知","content":"请勿共享验证码"}]}}"#).is_ok());
        assert!(check_body("<html>课程 9010</html>").is_ok());
        assert!(check_body("<html>验证码使用说明</html>").is_ok());
    }
    // 验证课程名称的 HTML 实体只解码一层，不改变原本应显示的实体文本。
    #[test] fn course_attributes_decode_exactly_once() {
        let page = r#"stucoursemiddle?courseid=1&amp;clazzid=2&amp;cpi=3 <p class="course-name" title="A&quot;B &amp;amp; C">"#;
        assert_eq!(parse_courses(page).unwrap()[0].3, "A\"B &amp; C");
    }
    // 验证通知只用 UUID 标识，兼容数值状态而不接受字符串冒充布尔值。
    #[test] fn upstream_uuid_not_guessed_id() {
        assert!(parse_notices(r#"{"status":true,"notices":{"list":[{"id":42,"title":"公告","content":"x"}],"lastPage":true}}"#, false).is_err());
        let (items,_,done) = parse_notices(r#"{"status":1,"notices":{"list":[{"uuid":"abc","title":"公告","content":"x"}],"lastPage":1}}"#, false).unwrap();
        assert_eq!(items[0].id,"abc"); assert!(done);
        assert_eq!(flag(Some(&serde_json::json!("false"))), None);
    }
    // 验证采集的 Cookie 不会跨主机发送，导出后再恢复仍受读取路径限制。
    #[test] fn captured_cookie_stays_on_exact_target_host() {
        use reqwest::cookie::CookieStore;
        // 用给定主机构造测试 Cookie，其他属性不变，便于比较匹配行为。
        let cookie = |domain: &str| XxtCookie { name: "session".into(), value: "secret".into(), domain: domain.into(), path: "/".into(), secure: true };
        let a = Url::parse("https://mooc1.chaoxing.com/mooc2/work/list").unwrap();
        let b = Url::parse("https://notice.chaoxing.com/pc/notice/getNoticeList").unwrap();
        let jar = cookie_jar(vec![cookie("mooc1.chaoxing.com")]).unwrap();
        assert!(jar.cookies(&a).is_some());
        assert!(jar.cookies(&b).is_none());
        let jar = cookie_jar(vec![cookie("mooc1.chaoxing.com"), cookie("notice.chaoxing.com")]).unwrap();
        assert!(jar.cookies(&b).is_some());
        assert!(cookie_jar(vec![cookie("chaoxing.com")]).is_err());
        assert!(cookie_jar(vec![cookie("new.chaoxing.com")]).is_err());
        let client = XxtClient::from_jar(jar).unwrap();
        let snapshot = client.session_cookies().unwrap();
        let restored = cookie_jar(snapshot).unwrap();
        assert!(restored.cookies(&b).is_some());
        assert!(restored.cookies(&Url::parse("https://notice.chaoxing.com/other").unwrap()).is_none());
        assert!(restored.cookies(&Url::parse("https://mooc1-1.chaoxing.com/mooc2/work/list").unwrap()).is_none());
    }
    // 验证已交和未交状态按已知完整标签识别，含混文字保持未知。
    #[test] fn completion_matches_primary_status_contract() {
        for status in ["已完成", "已提交", "待批阅", "批阅中", "已批阅", "已批改", "作业已提交（待批阅）"] { assert_eq!(submission_status(status),Some(true)); }
        for status in ["待提交", "未提交", "未完成", "进行中", "已截止（未交）"] { assert_eq!(submission_status(status),Some(false)); }
        for status in ["", "尚未提交（已完成部分）", "未提交 已提交", "未知", "未批阅"] { assert_eq!(submission_status(status),None); }
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    const NOTICE_FIRST: &str = r#"{"status":true,"notices":{"lastPage":0,"lastGetId":"synthetic-page-one","list":[{"uuid":"synthetic-notice-one","title":"合成通知一","content":"<p>合成内容一</p>"}]}}"#;
    const NOTICE_SECOND: &str = r#"{"status":true,"notices":{"lastPage":0,"lastGetId":"synthetic-page-two","list":[{"uuid":"synthetic-notice-two","title":"合成通知二","content":"<p>合成内容二</p>"}]}}"#;
    // 为通知读取测试按顺序配置账号页和指定的通知分页响应。
    fn notice_client(pages: &[&str]) -> XxtClient {
        let mut replies = std::collections::VecDeque::from([("/base".into(), "var uid = '123';".into())]);
        for page in pages { replies.push_back(("/pc/notice/getNoticeList".into(), (*page).into())); }
        let mut client = XxtClient::new(vec![]).unwrap();
        client.transport = Some(Mutex::new(replies)); client
    }
    // 验证读过两页通知后能识别约定的终止响应，并保留此前两页的记录。
    #[tokio::test]
    async fn notice_snapshot_accepts_exact_exhaustion_after_two_nonempty_pages() {
        let client = notice_client(&[NOTICE_FIRST, NOTICE_SECOND, r#"{"status":true}"#]);
        let snapshot = client.snapshot(&["notices".into()],None).await.unwrap();
        assert_eq!(snapshot.records.len(), 2);
        assert_eq!(snapshot.records[0].id, "synthetic-notice-one");
        assert_eq!(snapshot.records[1].id, "synthetic-notice-two");
        assert_eq!(snapshot.records[1].notes, "合成内容二");
        assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
    }
    // 验证精简终止响应不能出现在初始页，续页也不能将近似响应误判为结束。
    #[tokio::test]
    async fn notice_snapshot_rejects_initial_sentinel_and_nonexact_continuations() {
        assert!(notice_client(&[r#"{"status":true}"#]).snapshot(&["notices".into()],None).await.is_err());
        for page in [
            r#"{"status":true,"error":"synthetic"}"#,
            r#"{"status":true,"message":"synthetic"}"#,
            r#"{"status":true,"other":null}"#,
            r#"{"status":true,"notices":null}"#,
            r#"{"status":false}"#,
            r#"{"status":null}"#,
            r#"{"status":1}"#,
        ] {
            assert!(notice_client(&[NOTICE_FIRST, page]).snapshot(&["notices".into()],None).await.is_err());
        }
    }
    // 验证检查点缺少有效的页码、游标历史或已读取记录时，不能凭终止响应结束读取。
    #[tokio::test]
    async fn notice_sentinel_rejects_inconsistent_checkpoint_context() {
        for invalid in 0..5 {
            let mut cursor = XxtFetchCursor::new(vec!["notices".into()]).unwrap();
            cursor.stage = 3; cursor.account_key = Some("123".into());
            cursor.notice_page = 1; cursor.notice_cursor = "synthetic-page-one".into();
            cursor.notice_seen.insert(cursor.notice_cursor.clone());
            cursor.push(parse_notices(NOTICE_FIRST, false).unwrap().0.remove(0)).unwrap();
            match invalid {
                0 => cursor.notice_page = 0,
                1 => cursor.notice_cursor.clear(),
                2 => cursor.notice_seen.clear(),
                3 => { cursor.notice_seen.clear(); cursor.notice_seen.insert("different-synthetic-cursor".into()); }
                _ => { cursor.records.clear(); cursor.seen.clear(); }
            }
            assert!(notice_client(&[r#"{"status":true}"#]).read_batch(cursor,Duration::from_secs(60),None).await.is_err());
        }
    }
    // 验证最后一页的布尔标志和整数标志都能结束通知读取，无需再请求下一页。
    #[tokio::test]
    async fn notice_snapshot_still_stops_on_boolean_or_numeric_last_page() {
        for page in [NOTICE_FIRST.replace(r#""lastPage":0"#, r#""lastPage":true"#), NOTICE_FIRST.replace(r#""lastPage":0"#, r#""lastPage":1"#)] {
            let client = notice_client(&[&page]);
            let snapshot = client.snapshot(&["notices".into()],None).await.unwrap();
            assert_eq!(snapshot.records.len(), 1);
            assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
        }
    }
    const WORK_LIST: &str = r#"<ul><li onkeydown="key()" tabindex="0" data="https://mooc1.chaoxing.com/mooc-ans/mooc2/work/task?workId=7&amp;enc=private" onclick="goTask(this);"><p class="fl overHidden2"><span>已交&amp;作业</span></p><p class="fl status">待批阅</p><p class="time">已截止</p></li><li tabindex="0" onclick="goTask(this);" data="https://mooc1.chaoxing.com/mooc2/work/task?workId=8"><p class="overHidden2 fl">待办</p><p class="status fl">未交</p><p class="time"><span>剩余8小时</span></p></li></ul>"#;
    // 为作业读取测试配置账号页、可选课程列表、课程入口和作业列表，并固定接收时间。
    fn work_client(list: &str, courses: bool) -> XxtClient {
        let mut replies = std::collections::VecDeque::from([("/base".into(), "var uid = '123'; var fid = '456';".into())]);
        if courses { replies.push_back(("/mooc2-ans/visit/courselistdata".into(), r#"stucoursemiddle?courseid=1&amp;clazzid=2&amp;cpi=3 <p class="course-name" title="课程">"#.into())); }
        replies.push_back(("/visit/stucoursemiddle".into(), r#"<input id="workEnc" value="private">"#.into()));
        replies.push_back(("/mooc2/work/list".into(), list.into()));
        let mut client = XxtClient::new(vec![]).unwrap();
        client.transport = Some(Mutex::new(replies)); client.transport_time = Some((None,chrono::DateTime::parse_from_rfc3339("2026-12-30T15:00:37Z").unwrap().to_utc())); client
    }
    #[test]
    fn work_navigation_is_bound_to_the_list_entry() {
        let scope = ReadScope::Work { id: "8", course: "1", class: "2" };
        let entry = Url::parse("https://mooc1.chaoxing.com/mooc2/work/task?workId=8").unwrap();
        assert!(scope.permits(&entry, 0, false));
        assert!(!scope.permits(&entry, 0, true));
        assert!(!scope.permits(&entry, 1, false));
        let page = entry.join("/mooc-ans/mooc2/work/dowork?workId=8&courseId=1&classId=2").unwrap();
        assert!(scope.permits(&page, 1, false));
        assert!(!scope.permits(&page, 0, false));
        assert!(!scope.permits(&page, 2, false));
        assert!(!ReadScope::List.permits(&page, 1, false));
        for target in ["?workId=7", "?workId=8&workid=9", "?workId=8&courseId=3", "?workId=8&classId=3",
            "https://evil.test/mooc2/work/dowork?workId=8", "/exam-ans/exam/test/examcode/examlist?workId=8",
            "/mooc2/work/submit?workId=8", "http://mooc1.chaoxing.com/mooc2/work/dowork?workId=8"] {
            assert!(!scope.permits(&page.join(target).unwrap(), 1, false), "{target}");
        }
    }

    #[tokio::test]
    async fn assignment_page_replaces_estimate_without_exposing_content() {
        let client = work_client(WORK_LIST, true);
        let html = r#"<div class="detailsHead"><div class="infoHead"><p>作答时间:<em>12-28 10:03</em>至<em>12-31 07:03</em></p></div></div><input id="workId" value="8"><p>private-question</p>"#;
        client.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), html.into()));
        let snapshot = client.snapshot(&["assignments".into()], None).await.unwrap();
        let record = &snapshot.records[1];
        assert_eq!(record.start.as_deref(), Some("2026-12-28T10:03:00+08:00"));
        assert_eq!(record.due.as_deref(), Some("2026-12-31T07:03:00+08:00"));
        assert!(record.date.is_none() && record.due_estimate.is_none());
        let saved = serde_json::to_string(&snapshot).unwrap();
        assert!(!saved.contains("private") && !saved.contains("/work/task") && !saved.contains("预计截止"));
        assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
    }

    #[tokio::test]
    async fn assignment_pages_are_read_in_order_and_reject_mismatched_ids() {
        let list = WORK_LIST.replace("待批阅", "待提交").replace("已截止", "剩余1天");
        for second in ["8", "9"] {
            let client = work_client(&list, true);
            for (path, id) in [("/mooc-ans/mooc2/work/task", "7"), ("/mooc2/work/task", second)] {
                let html = format!(r#"<input id="workId" value="{id}"><div class="detailsHead"><div class="infoHead"><p>作答时间:12-28 10:03至12-31 07:0{id}</p></div></div>"#);
                client.transport.as_ref().unwrap().lock().await.push_back((path.into(), html));
            }
            let result = client.snapshot(&["assignments".into()], None).await;
            if second == "9" {
                assert!(result.err().unwrap().contains("编号不一致"));
            } else {
                let records = result.unwrap().records;
                assert_eq!(records[0].due.as_deref(), Some("2026-12-31T07:07:00+08:00"));
                assert_eq!(records[1].due.as_deref(), Some("2026-12-31T07:08:00+08:00"));
            }
        }
    }

    #[tokio::test]
    async fn assignment_scope_skips_closed_submitted_unknown_and_zero_time() {
        for (status, time) in [("待批阅","剩余8小时"), ("未交","已截止"), ("未知","剩余8小时"),
            ("未交","剩余0秒"), ("未提交","未知"), ("已截止（未交）","剩余8小时"),
            ("未交","截止时间：2026-12-29 13:00")] {
            let list = WORK_LIST.replace("未交", status).replace("剩余8小时", time);
            let snapshot = work_client(&list, true).snapshot(&["assignments".into()], None).await.unwrap();
            assert_eq!(snapshot.records[1].source_completed, submission_status(status));
        }
    }

    // 作答时间无法确认时保留列表估算及原文。
    #[tokio::test]
    async fn assignment_snapshot_keeps_unknown_time_raw() {
        let client = work_client(WORK_LIST, true);
        client.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), "<div class=\"detailsHead\"></div>".into()));
        let snapshot = client.snapshot(&["assignments".into()],None).await.unwrap();
        assert_eq!(snapshot.records.len(), 2);
        let first = &snapshot.records[0]; let second = &snapshot.records[1];
        assert_eq!(first.id, "1:2:7"); assert_eq!(first.title, "已交&作业");
        assert!(first.completed); assert_eq!(first.source_completed, Some(true));
        assert_eq!(second.id, "1:2:8"); assert!(!second.completed);
        assert!(first.due.is_none()); assert!(first.notes.contains("截止未知"));
        assert_eq!(second.due.as_deref(),Some("2026-12-31T07:00:00+08:00"));
        assert!(second.due_estimate.is_some());
        for record in &snapshot.records { assert_eq!(record.url,BASE); }
        assert!(second.notes.contains("时间（读取时平台原文）：剩余8小时"));
        assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
    }
    // 验证剩余时长估算保留原精度、能跨年，并在服务器时间无效时改用接收时间。
    #[tokio::test]
    async fn assignment_snapshot_estimates_precision_and_calendar_rollover() {
        for (raw, expected, precision) in [
            ("剩余49小时50分钟","2027-01-02T00:50:00+08:00","minute"),
            ("剩余2小时","2026-12-31T01:00:00+08:00","hour"),
            ("剩余1分钟2秒","2026-12-30T23:01:39+08:00","second"),
            ("剩余2天","2027-01-01","day"),
            ("剩余1天2小时3分钟","2027-01-01T01:03:00+08:00","minute"),
            ("剩余0秒","2026-12-30T23:00:37+08:00","second"),
            ("剩余400天","2028-02-03","day"),
        ] {
            let list=WORK_LIST.replace("剩余8小时",raw);
            let mut client=work_client(&list,true);
            if raw != "剩余0秒" {
                client.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), "<div class=\"detailsHead\"></div>".into()));
            }
            client.transport_time=Some((Some("Wed, 30 Dec 2026 15:00:37 GMT".into()),chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z").unwrap().to_utc()));
            let snapshot=client.snapshot(&["assignments".into()],None).await.unwrap();
            let record=&snapshot.records[1];
            assert_eq!(record.due.as_deref().or(record.date.as_deref()),Some(expected));
            let estimate=serde_json::to_value(record.due_estimate.as_ref().unwrap()).unwrap();
            assert_eq!(estimate["precision"],precision); assert_eq!(estimate["basis"],"server");
            assert_eq!(estimate["remaining"],raw); assert_eq!(estimate["observedAt"],"2026-12-30T15:00:37+00:00");
            if precision=="day" { assert!(record.due.is_none()); }
            assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
        }
        for raw in ["未知","已截止","剩余-2小时","剩余不到2小时","剩余2","剩余4000000天","剩余9223372036854775807秒","剩余999999999999999999999天"] {
            let snapshot=work_client(&WORK_LIST.replace("剩余8小时",raw),true).snapshot(&["assignments".into()],None).await.unwrap();
            let record=&snapshot.records[1]; assert!(record.due.is_none()&&record.date.is_none()&&record.due_estimate.is_none(),"{raw}");
        }
        for date in [None,Some("invalid HTTP date".into())] {
            let mut client=work_client(&WORK_LIST.replace("剩余8小时","剩余49小时50分钟"),true);
            client.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), "<div class=\"detailsHead\"></div>".into()));
            client.transport_time=Some((date,chrono::DateTime::parse_from_rfc3339("2026-12-30T15:00:37Z").unwrap().to_utc()));
            let snapshot=client.snapshot(&["assignments".into()],None).await.unwrap();
            let record=&snapshot.records[1];
            assert_eq!(record.due.as_deref(),Some("2027-01-02T00:50:00+08:00"));
            assert_eq!(serde_json::to_value(record.due_estimate.as_ref().unwrap()).unwrap()["basis"],"local");
        }
    }
    // 验证明写年份的截止时间优先于剩余时长，缺少年份则不当作精确截止。
    #[tokio::test]
    async fn assignment_list_explicit_year_deadline_survives_snapshot() {
        let list = WORK_LIST.replace("剩余8小时", "作答时间：2026-11-01 08:00 至 2026-12-01 18:30 剩余49小时50分钟");
        let snapshot = work_client(&list, true).snapshot(&["assignments".into()],None).await.unwrap();
        assert_eq!(snapshot.records[1].start.as_deref(), Some("2026-11-01T08:00:00+08:00"));
        assert_eq!(snapshot.records[1].due.as_deref(), Some("2026-12-01T18:30:00+08:00"));
        assert!(snapshot.records[1].due_estimate.is_none());
        assert_eq!(deadline("截止时间：2026-12-02 19:20").as_deref(), Some("2026-12-02T19:20:00+08:00"));
        assert!(deadline("截止时间：12-02 19:20").is_none());
    }
    // 验证未知列表、缺字段、重复作业、总数不符或无效标识都会使读取失败。
    #[tokio::test]
    async fn assignment_unknown_partial_and_duplicate_lists_fail_closed() {
        for list in ["<html>changed</html>".to_owned(), WORK_LIST.replace("status fl", "missing"), format!("{WORK_LIST}{WORK_LIST}"), format!("{WORK_LIST}<div><div><span>0/3</span></div></div>")] {
            assert!(work_client(&list, true).snapshot(&["assignments".into()],None).await.is_err());
        }
        for url in ["http://mooc1.chaoxing.com/mooc2/work/task?workId=7", "https://user@mooc1.chaoxing.com/mooc2/work/task?workId=7", "https://evil.test/mooc2/work/task?workId=7", "https://mooc1.chaoxing.com/mooc2/work/taskattack?workId=7", "https://mooc1.chaoxing.com/mooc2/work/task?workId=7&workid=8"] { assert!(work_identity(url).is_err()); }
    }
    // 验证旧检查点可从读到一半的课程继续且不重复，同时拒绝身份索引变化或重复记录。
    #[tokio::test]
    async fn assignment_old_partial_course_cursor_resumes_without_duplicates() {
        let first = work_client(WORK_LIST, true);
        first.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), "<div class=\"detailsHead\"></div>".into()));
        let initial = first.snapshot(&["assignments".into()],None).await.unwrap();
        let mut cursor = XxtFetchCursor::new(vec!["assignments".into()]).unwrap();
        cursor.account_key = Some("123".into()); cursor.stage = 1;
        cursor.courses = vec![("1".into(),"2".into(),"3".into(),"课程".into())];
        cursor.work_ids = Some(vec!["7".into(),"8".into()]); cursor.work_index = 1;
        cursor.push(initial.records[0].clone()).unwrap();
        let client = work_client(WORK_LIST, false);
        client.transport.as_ref().unwrap().lock().await.push_back(("/mooc2/work/task".into(), r#"<div class="detailsHead"><div class="infoHead"><p>作答时间:12-28 10:03至12-31 07:03</p></div></div>"#.into()));
        match client.read_batch(cursor.clone(),Duration::from_secs(60),None).await.unwrap() {
            XxtBatch::Complete(snapshot) => {
                assert_eq!(snapshot.records.len(), 2);
                assert_eq!(snapshot.records[0].id,"1:2:7");
                assert_eq!(snapshot.records[1].id,"1:2:8");
                assert_eq!(snapshot.records[1].due.as_deref(), Some("2026-12-31T07:03:00+08:00"));
            }
            _ => panic!("one bounded course should complete without another checkpoint"),
        }
        assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
        cursor.work_ids = Some(vec!["8".into(),"7".into()]);
        let mut duplicate = cursor.clone();
        duplicate.records.push(duplicate.records[0].clone());
        assert!(work_client(WORK_LIST, false).read_batch(duplicate,Duration::from_secs(60),None).await.is_err());
        assert!(work_client(WORK_LIST, false).read_batch(cursor,Duration::from_secs(60),None).await.is_err());
    }
    // 验证缺少较新来源状态字段的旧记录仍可读取，未知状态保持未知。
    #[test] fn old_grant_records_remain_readable() {
        let record: XxtRecord = serde_json::from_str(r#"{"id":"1","title":"旧作业","notes":"","due":null,"category":"assignments","url":"https://i.chaoxing.com/base"}"#).unwrap();
        assert!(record.start.is_none()); assert!(record.source_completed.is_none()); assert!(!record.source_closed);
        let value = serde_json::to_value(record).unwrap();
        assert!(value.get("sourceCompleted").is_some()); assert!(value.get("sourceClosed").is_some());
    }
    // 验证预算耗尽时不发请求，直接原样保留未完成的检查点。
    #[tokio::test] async fn exhausted_budget_preserves_checkpoint_without_network() {
        let client = XxtClient::new(Vec::new()).unwrap();
        let cursor = XxtFetchCursor::new(vec!["exams".into()]).unwrap();
        let encoded = serde_json::to_string(&cursor).unwrap();
        match client.read_batch(cursor,Duration::ZERO,None).await.unwrap() {
            XxtBatch::Pending(cursor, records) => { assert!(records.is_empty()); assert_eq!(serde_json::to_string(&cursor).unwrap(),encoded); }
            XxtBatch::Complete(_) => panic!("an unread list cannot be complete"),
        }
    }
    // 验证考试仅允许访问列表接口，并拒绝重复的读取分类。
    #[test] fn exam_list_only_not_exam_operations() {
        assert!(checked_url(crate::xxt_exam::EXAM_LIST).is_ok());
        for path in ["examnotes","submit","answer"] {
            assert!(checked_url(&format!("https://mooc1.chaoxing.com/exam-ans/exam/test/examcode/{path}")).is_err());
        }
        assert!(XxtFetchCursor::new(vec!["exams".into(),"exams".into()]).is_err());
    }
    // 验证考试快照只需要账号页和考试列表就能产出稳定标识。
    #[tokio::test] async fn complete_exam_snapshot_uses_only_profile_and_list() {
        let mut client = XxtClient::new(Vec::new()).unwrap();
        client.transport = Some(Mutex::new(std::collections::VecDeque::from([
            ("/base".into(),"var uid = '123';".into()),
            ("/exam-ans/exam/test/examcode/examlist".into(),include_str!("../tests/fixtures/xxt/exam-table.synthetic.html").into()),
        ])));
        let snapshot = client.snapshot(&["exams".into()],None).await.unwrap();
        assert_eq!(snapshot.records.len(),1); assert_eq!(snapshot.records[0].id,"10:20:30");
        assert!(client.transport.as_ref().unwrap().lock().await.is_empty());
    }
    fn progress_work_client(courses: bool) -> XxtClient {
        let mut client = work_client(WORK_LIST, courses);
        client.transport.as_mut().unwrap().get_mut().push_back(("/mooc2/work/task".into(),
            r#"<div class="detailsHead"><div class="infoHead"><p>作答时间:12-28 10:03至12-31 07:03</p></div></div><p>private</p>"#.into()));
        client
    }
    // 创建用于测试的进度观察者，并返回按发送顺序收集的消息列表。
    fn observe() -> (crate::xxt_progress::Observer,Arc<std::sync::Mutex<Vec<crate::xxt_progress::XxtReadProgress>>>) {
        let messages=Arc::new(std::sync::Mutex::new(Vec::new()));let output=messages.clone();
        (crate::xxt_progress::ReadObserver::new("synthetic-operation".into(),move |p|output.lock().unwrap().push(p)),messages)
    }
    // 验证作业读取只上报选中阶段，课程读完后才计数，且进度不包含私密数据。
    #[tokio::test]
    async fn progress_reports_selected_phases_and_completed_course_counts() {
        let (observer,messages)=observe();
        progress_work_client(true).snapshot(&["assignments".into()],Some(&observer)).await.unwrap();
        let messages=messages.lock().unwrap();
        assert_eq!(messages.iter().map(|p|p.stage).collect::<Vec<_>>(),vec!["authenticating","courses","courses","assignments","assignments","assignments","assignments"]);
        assert!(messages.windows(2).all(|pair|pair[1].sequence==pair[0].sequence+1));
        let last=messages.last().unwrap();assert_eq!((last.courses_read,last.courses_total,last.assignments_read,last.exams_read,last.notices_read),(1,Some(1),2,0,0));
        assert!(messages.iter().filter(|p|p.assignments_read<2).all(|p|p.courses_read==0));
        let public=serde_json::to_string(&*messages).unwrap();for secret in ["private","课程","workId","123","https"]{assert!(!public.contains(secret));}
    }
    // 验证通知进度从检查点恢复准确计数，空页计入页数而失败页不计入。
    #[tokio::test]
    async fn progress_resumes_exact_notice_counts_and_reports_empty_and_error_pages() {
        let mut cursor=XxtFetchCursor::new(vec!["notices".into()]).unwrap();cursor.stage=3;cursor.account_key=Some("123".into());cursor.notice_page=1;cursor.notice_cursor="synthetic-page-one".into();cursor.notice_seen.insert(cursor.notice_cursor.clone());cursor.push(parse_notices(NOTICE_FIRST,false).unwrap().0.remove(0)).unwrap();
        let (observer,messages)=observe();
        notice_client(&[NOTICE_SECOND,r#"{"status":true}"#]).read_batch(cursor,Duration::from_secs(60),Some(&observer)).await.unwrap();
        let messages=messages.lock().unwrap();assert_eq!((messages[0].notices_read,messages[0].notice_pages_read),(1,1));let last=messages.last().unwrap();assert_eq!((last.notices_read,last.notice_pages_read),(2,3));assert!(messages.iter().all(|p|matches!(p.stage,"authenticating"|"notices")&&p.courses_total.is_none()));drop(messages);
        let (observer,messages)=observe();notice_client(&[r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#]).snapshot(&["notices".into()],Some(&observer)).await.unwrap();let messages=messages.lock().unwrap();let last=messages.last().unwrap();assert_eq!((last.notices_read,last.notice_pages_read),(0,1));drop(messages);
        let (observer,messages)=observe();assert!(notice_client(&[r#"{"status":false}"#]).snapshot(&["notices".into()],Some(&observer)).await.is_err());let messages=messages.lock().unwrap();assert!(messages.iter().all(|p|p.notices_read==0&&p.notice_pages_read==0));
    }
    // 验证从作业检查点恢复时继承已读取的数量，不会重复计数。
    #[tokio::test]
    async fn progress_resumed_assignment_counts_do_not_duplicate_previously_read_items() {
        let initial=progress_work_client(true).snapshot(&["assignments".into()],None).await.unwrap();
        let mut cursor=XxtFetchCursor::new(vec!["assignments".into()]).unwrap();cursor.stage=1;cursor.account_key=Some("123".into());cursor.courses=vec![("1".into(),"2".into(),"3".into(),"课程".into())];cursor.work_ids=Some(vec!["7".into(),"8".into()]);cursor.work_index=1;cursor.push(initial.records[0].clone()).unwrap();
        let (observer,messages)=observe();progress_work_client(false).read_batch(cursor,Duration::from_secs(60),Some(&observer)).await.unwrap();let messages=messages.lock().unwrap();assert_eq!((messages[0].assignments_read,messages[0].courses_read),(1,0));let last=messages.last().unwrap();assert_eq!((last.assignments_read,last.courses_read,last.courses_total),(2,1,Some(1)));
    }
    // 验证没有课程或仅读考试时，进度不会虚增课程或作业阶段。
    #[tokio::test]
    async fn progress_empty_courses_and_exam_only_reads_never_invent_course_work() {
        let client=XxtClient::fixture(vec![("/base".into(),"var uid = '123'; var fid = '456';".into()),("/mooc2-ans/visit/courselistdata".into(),"暂无课程".into())]);
        let (observer,messages)=observe();client.snapshot(&["assignments".into()],Some(&observer)).await.unwrap();let messages=messages.lock().unwrap();let last=messages.last().unwrap();assert_eq!((last.courses_read,last.courses_total,last.assignments_read),(0,Some(0),0));assert!(messages.iter().all(|p|p.stage!="assignments"));drop(messages);
        let client=XxtClient::fixture(vec![("/base".into(),"var uid = '123';".into()),("/exam-ans/exam/test/examcode/examlist".into(),include_str!("../tests/fixtures/xxt/exam-table.synthetic.html").into())]);
        let (observer,messages)=observe();client.snapshot(&["exams".into()],Some(&observer)).await.unwrap();let messages=messages.lock().unwrap();assert!(messages.iter().all(|p|matches!(p.stage,"authenticating"|"exams")&&p.courses_total.is_none()));assert_eq!(messages.last().unwrap().exams_read,1);
    }
}
