// 学习通私有诊断：以请求关联标识记录固定分类事件，并在工作区日志目录轮换保存。
// 地址仅保留允许的静态路径片段，剔除凭据、查询串与片段，避免采集认证秘密。
//! 私有 JSONL 格式第 1 版：UTC 时间戳、进程内的 request_id、从 0 开始的 hop，
//! method（GET/POST）、kind/reason（固定分类）、可选的 HTTP 状态码，
//! 以及 source/target {scheme, host, port, path}。不会直接序列化 URL：
//! 省略凭据、查询串和片段，只保留允许列表中的静态路由片段。
//! 未知、经过编码、纯数字或带参数的路径段一律替换为 <redacted>。
//! 每个文件最多 1 MiB，只保留上一份文件。不记录账号或载荷数据。
use std::{fs::{self, OpenOptions}, io::{self, Write}, path::{Path, PathBuf}, sync::{Mutex, atomic::{AtomicU64, Ordering}}};
use serde::Serialize;
use url::Url;

const LIMIT: u64 = 1024 * 1024;
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
#[derive(Serialize)]
pub(crate) struct SafeUrl { scheme: String, host: Option<String>, port: Option<u16>, path: String }
impl SafeUrl {
    // 生成日志可用的地址摘要，仅保留协议、主机、端口和已知的静态路径片段。
    fn from_url(url: &Url) -> Self {
        const SEGMENTS: &[&str] = &["base", "mooc2-ans", "mycourse", "stu", "visit", "courselistdata", "stucoursemiddle", "mooc2", "work", "list", "pc", "notice", "getNoticeList", "mooc-ans", "task", "dowork", "exam-ans", "exam", "test", "examcode", "examlist", "login", "antispider", "antispiderShowVerify.ac"];
        let mut path = String::new();
        for segment in url.path().split('/').skip(1).take(32) {
            path.push('/');
            path.push_str(if segment.is_empty() { "" } else if SEGMENTS.contains(&segment) { segment } else { "<redacted>" });
        }
        Self { scheme: url.scheme().chars().take(16).collect(), host: url.host_str().map(|h| h.chars().take(253).collect()), port: url.port_or_known_default(), path }
    }
}
#[derive(Serialize)]
struct Event { schema: u8, timestamp: String, request_id: u64, hop: usize, method: &'static str, kind: &'static str, reason: &'static str, status: Option<u16>, source: Option<SafeUrl>, target: Option<SafeUrl>, #[serde(skip_serializing_if="Option::is_none")] body: Option<BodyMetrics> }
pub(crate) struct XxtDiagnostics { directory: PathBuf, lock: Mutex<()> }
#[derive(Clone, Copy, Serialize)]
pub(crate) struct BodyMetrics { pub version: &'static str, pub framing: &'static str, pub expected_bytes: Option<u64>, pub received_bytes: usize, pub elapsed_ms: u128, pub headers_ms: u128, pub last_progress_ms: u128, pub chunk_count: usize, pub max_idle_ms: u128, pub outcome: &'static str }
impl XxtDiagnostics {
    // 将诊断日志定位到工作区的 logs 目录，实际写入时再建目录。
    pub(crate) fn new(root: &Path) -> Self { Self { directory: root.join("logs"), lock: Mutex::new(()) } }
    // 分配进程内的请求编号，用于关联同一次请求的多条日志。
    pub(crate) fn request_id() -> u64 { NEXT_REQUEST.fetch_add(1, Ordering::Relaxed) }
    // 记录请求或重定向的分类事件，写入前先对来源和目标地址脱敏。
    pub(crate) fn event(&self, id: u64, hop: usize, method: &'static str, kind: &'static str, reason: &'static str, source: Option<&Url>, target: Option<&Url>, status: Option<u16>) {
        let event = Event { schema: 1, timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), request_id: id, hop, method, kind, reason, status, source: source.map(SafeUrl::from_url), target: target.map(SafeUrl::from_url), body: None };
        if self.append(&event).is_err() { eprintln!("Learning-platform diagnostic log write failed"); }
    }
    // 记录正文传输的大小、耗时和结果，不保存正文内容。
    pub(crate) fn body(&self, id: u64, hop: usize, method: &'static str, url: &Url, status: u16, metrics: BodyMetrics) {
        let event = Event { schema: 1, timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), request_id: id, hop, method, kind: "body", reason: metrics.outcome, status: Some(status), source: Some(SafeUrl::from_url(url)), target: None, body: Some(metrics) };
        if self.append(&event).is_err() { eprintln!("Learning-platform diagnostic log write failed"); }
    }
    // 串行追加一条 JSONL 日志，超过大小上限时轮换并最多保留一个备份。
    fn append(&self, event: &Event) -> io::Result<()> {
        let _guard = self.lock.lock().map_err(|_| io::Error::other("diagnostic lock unavailable"))?;
        let mut line = serde_json::to_vec(event)?;
        line.push(b'\n');
        if line.len() as u64 > LIMIT { return Err(io::Error::other("diagnostic event too large")); }
        fs::create_dir_all(&self.directory)?;
        let current = self.directory.join("xxt-diagnostics.jsonl");
        let previous = self.directory.join("xxt-diagnostics.previous.jsonl");
        let size = match fs::metadata(&current) { Ok(m) => m.len(), Err(e) if e.kind() == io::ErrorKind::NotFound => 0, Err(e) => return Err(e) };
        if size + line.len() as u64 > LIMIT {
            match fs::remove_file(&previous) { Ok(()) => (), Err(e) if e.kind() == io::ErrorKind::NotFound => (), Err(e) => return Err(e) }
            // 不得把已经超过大小限制的日志文件保留为备份。
            if size > LIMIT { fs::remove_file(&current)?; } else { fs::rename(&current, &previous)?; }
        }
        OpenOptions::new().create(true).append(true).open(current)?.write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // 验证课程入口只保留完全匹配的静态路径片段，查询和片段内容不落盘。
    #[test]
    fn course_landing_static_route_keeps_dynamic_values_private() {
        let url = Url::parse("https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stu?courseid=private&enc=secret#token").unwrap();
        let safe = serde_json::to_value(SafeUrl::from_url(&url)).unwrap();
        assert_eq!(safe["path"], "/mooc2-ans/mycourse/stu");
        let text = safe.to_string();
        for secret in ["private", "secret", "token", "courseid"] { assert!(!text.contains(secret)); }
        let adjacent = Url::parse("https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/stuattack/private").unwrap();
        assert_eq!(SafeUrl::from_url(&adjacent).path, "/mooc2-ans/mycourse/<redacted>/<redacted>");
    }
    // 验证反复写入后只保留两份限长日志，且两份都不含地址中的敏感信息。
    #[test]
    fn diagnostic_privacy_and_rotation() {
        let root = tempfile::tempdir().unwrap();
        let log = XxtDiagnostics::new(root.path());
        assert!(!root.path().join("logs").exists());
        let url = Url::parse("https://account:password@example.org:444/login/private-account/123/%74oken/task;session=secret?token=secret#secret").unwrap();
        for _ in 0..4000 { log.event(1, 0, "GET", "start", "request", Some(&url), None, None); }
        let directory = root.path().join("logs");
        for name in ["xxt-diagnostics.jsonl", "xxt-diagnostics.previous.jsonl"] {
            let bytes = fs::read(directory.join(name)).unwrap();
            assert!(bytes.len() as u64 <= LIMIT);
            let text = String::from_utf8(bytes).unwrap();
            for secret in ["password", "private-account", "%74oken", "session", "secret", "userinfo", "query"] { assert!(!text.contains(secret), "{secret}"); }
            for line in text.lines() { let event: serde_json::Value = serde_json::from_str(line).unwrap(); assert_eq!(event["source"]["path"], "/login/<redacted>/<redacted>/<redacted>/<redacted>"); }
        }
        assert_eq!(fs::read_dir(directory).unwrap().count(), 2);
    }
}
