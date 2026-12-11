// SPDX-License-Identifier: AGPL-3.0-or-later
// 公共节假日下载边界：校验来源与逐跳重定向，以有界响应返回公开节假日文本。
// 使用独立 HTTP 客户端和超时限制，不复用学习通 Cookie、账号客户端或教务网络状态。
//! 下载公开节假日数据时，不共用账号客户端、Cookie 或 WebView 网络连接。
use std::time::Duration;
use reqwest::{header::{CONTENT_TYPE, LOCATION}, redirect::Policy, Client};
use serde::Serialize;
use url::Url;

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HolidaySource {
    pub body: String,
    pub content_type: String,
}

// 仅允许不含凭据、查询参数或片段的 HTTPS 节假日来源。
fn validate_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty()
        || url.password().is_some() || url.query().is_some() || url.fragment().is_some()
    {
        return Err("HOLIDAY_INVALID_URL".into());
    }
    Ok(())
}

// 构造不保留 Cookie、不发送来源标头且由调用方检查重定向的独立客户端配置。
fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .cookie_store(false)
        .referer(false)
        .redirect(Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(REQUEST_TIMEOUT)
}

// 将网络异常归类为固定错误码，只区分超时、连接异常和其他传输失败。
// 不要把 reqwest 的错误格式化成文本，因为其中可能包含来源 URL 或响应细节。
fn transport_error(error: reqwest::Error) -> String {
    if error.is_timeout() { "HOLIDAY_TIMEOUT" }
    else if error.is_connect() { "HOLIDAY_TLS_OR_CONNECTION_ERROR" }
    else { "HOLIDAY_TRANSPORT_ERROR" }.into()
}

// 逐跳检查地址并限制跳转次数与响应体大小，返回 UTF-8 正文和内容类型。
async fn download(client: &Client, mut url: Url) -> Result<HolidaySource, String> {
    validate_url(&url)?;
    for redirects in 0..=MAX_REDIRECTS {
        let mut response = client.get(url.clone()).send().await.map_err(transport_error)?;
        let status = response.status();
        if status.is_redirection() {
            if redirects == MAX_REDIRECTS { return Err("HOLIDAY_TOO_MANY_REDIRECTS".into()); }
            let location = response.headers().get(LOCATION).and_then(|v| v.to_str().ok())
                .ok_or_else(|| "HOLIDAY_INVALID_REDIRECT".to_owned())?;
            let next = url.join(location).map_err(|_| "HOLIDAY_INVALID_REDIRECT".to_owned())?;
            validate_url(&next).map_err(|_| "HOLIDAY_UNSAFE_REDIRECT".to_owned())?;
            url = next;
            continue;
        }
        if !status.is_success() { return Err(format!("HOLIDAY_HTTP_{}", status.as_u16())); }
        if response.content_length().is_some_and(|length| length > MAX_BODY_BYTES as u64) {
            return Err("HOLIDAY_RESPONSE_TOO_LARGE".into());
        }
        let content_type = response.headers().get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            // 检查流式读取的实际字节数，不只看不可信的 Content-Length 标头。
            if chunk.len() > MAX_BODY_BYTES - bytes.len() {
                return Err("HOLIDAY_RESPONSE_TOO_LARGE".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let body = String::from_utf8(bytes).map_err(|_| "HOLIDAY_INVALID_UTF8".to_owned())?;
        return Ok(HolidaySource { body, content_type });
    }
    unreachable!("redirect loop always returns at its limit")
}

// 下载公开节假日数据，为重定向和读取正文共用同一个总时限。
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn fetch_holiday_source(url: String) -> Result<HolidaySource, String> {
    let url = Url::parse(&url).map_err(|_| "HOLIDAY_INVALID_URL".to_owned())?;
    validate_url(&url)?;
    let client = client_builder().build().map_err(|_| "HOLIDAY_CLIENT_ERROR".to_owned())?;
    // 限制整个操作的用时，包括每一跳重定向和响应正文的流式读取。
    tokio::time::timeout(REQUEST_TIMEOUT, download(&client, url)).await
        .map_err(|_| "HOLIDAY_TIMEOUT".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener, sync::Arc, thread};

    // 启动本机 TLS 测试服务，返回访问地址和测试证书，并检查请求不带凭据和来源标头。
    fn https_server(response: Vec<u8>, requests: usize) -> (Url, reqwest::Certificate, thread::JoinHandle<()>) {
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let cert = reqwest::Certificate::from_der(generated.cert.der().as_ref()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("https://localhost:{}/fixture", listener.local_addr().unwrap().port())).unwrap();
        let worker = thread::spawn(move || {
            for _ in 0..requests {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(config.clone())).unwrap(), socket);
                let mut headers = Vec::new();
                let mut byte = [0];
                while headers.len() < 16384 && !headers.ends_with(b"\r\n\r\n") {
                    match tls.read(&mut byte) { Ok(1) => headers.push(byte[0]), _ => return }
                }
                let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
                assert!(!headers.contains("\r\ncookie:"));
                assert!(!headers.contains("\r\nauthorization:"));
                assert!(!headers.contains("\r\nproxy-authorization:"));
                assert!(!headers.contains("\r\nreferer:"));
                let _ = tls.write_all(&response);
                let _ = tls.flush();
            }
        });
        (url, cert, worker)
    }

    // 用隔离的本机 TLS 响应完成一次下载，再等待测试服务退出。
    async fn fixture(response: Vec<u8>) -> Result<HolidaySource, String> {
        let (url, cert, worker) = https_server(response, 1);
        let client = client_builder().no_proxy().add_root_certificate(cert).build().unwrap();
        let result = download(&client, url).await;
        worker.join().unwrap();
        result
    }

    // 在独立进程中验证默认客户端遵循 HTTPS 代理设置，且代理隧道仍要求可信 TLS。
    #[test]
    fn holiday_transport_honors_environment_proxy() {
        use base64::Engine;
        use std::{process::{Command, Stdio}, time::Instant};
        const CHILD: &str = "CAMPUS_HOLIDAY_PROXY_TEST_CHILD";
        const CERT: &str = "CAMPUS_HOLIDAY_PROXY_TEST_CERT";
        const ADDRESS: &str = "CAMPUS_HOLIDAY_PROXY_TEST_ADDRESS";

        if std::env::var_os(CHILD).is_some() {
            let der = base64::engine::general_purpose::STANDARD
                .decode(std::env::var(CERT).unwrap()).unwrap();
            let address: std::net::SocketAddr = std::env::var(ADDRESS).unwrap().parse().unwrap();
            // 即使直接连接，也只会访问测试服务，不会查询公共 DNS 或访问外部网络。
            // 只有先完成真正的 HTTP CONNECT，再通过 TLS 验证，才能被测试服务接受。
            let client = client_builder()
                .add_root_certificate(reqwest::Certificate::from_der(&der).unwrap())
                .resolve("proxy-only.invalid", address)
                .timeout(Duration::from_secs(2))
                .connect_timeout(Duration::from_secs(2))
                .build().unwrap();
            let url = Url::parse(&format!("https://proxy-only.invalid:{}/fixture", address.port())).unwrap();
            let result = tokio::runtime::Runtime::new().unwrap().block_on(download(&client, url)).unwrap();
            assert_eq!(result.body, r#"{"days":[]}"#);
            assert_eq!(result.content_type, "application/json");
            return;
        }

        let generated = rcgen::generate_simple_self_signed(vec!["proxy-only.invalid".into()]).unwrap();
        let der = base64::engine::general_purpose::STANDARD.encode(generated.cert.der().as_ref());
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![generated.cert.der().clone()], key.into()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || -> bool {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    _ => return false,
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            // 为代理测试读取有大小上限的完整请求头。
            fn headers(stream: &mut impl Read) -> Option<String> {
                let mut bytes = Vec::new();
                let mut byte = [0];
                while bytes.len() < 16384 && !bytes.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).ok()? != 1 { return None; }
                    bytes.push(byte[0]);
                }
                String::from_utf8(bytes).ok()
            }
            let Some(connect) = headers(&mut socket) else { return false };
            assert!(connect.starts_with(&format!("CONNECT proxy-only.invalid:{} HTTP/1.1\r\n", address.port())), "proxy fixture received unexpected CONNECT line: {:?}", connect.lines().next());
            if socket.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err() { return false; }
            let mut tls = rustls::StreamOwned::new(
                rustls::ServerConnection::new(Arc::new(config)).unwrap(), socket);
            let Some(request) = headers(&mut tls) else { return false };
            let request = request.to_ascii_lowercase();
            if !request.starts_with("get /fixture http/1.1\r\n")
                || ["cookie", "authorization", "proxy-authorization", "referer"].iter()
                    .any(|name| request.contains(&format!("\r\n{name}:"))) {
                return false;
            }
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"days\":[]}")
                .and_then(|_| tls.flush()).is_ok()
        });
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["holiday_transport_honors_environment_proxy", "--test-threads=1"])
            .env(CHILD, "1").env(CERT, der).env(ADDRESS, address.to_string())
            .stdout(Stdio::piped()).stderr(Stdio::piped());
        // 只修改子进程的环境变量，并行测试仍使用用户原有的设置。
        for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            command.env_remove(name);
        }
        for name in ["HTTPS_PROXY", "https_proxy"] {
            command.env(name, format!("http://{address}"));
        }
        for name in ["NO_PROXY", "no_proxy"] { command.env(name, ""); }
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let succeeded = loop {
            match child.try_wait().unwrap() {
                Some(status) => break status.success(),
                None if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                None => {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    break false;
                }
            }
        };
        let output = child.wait_with_output().unwrap();
        let connected = worker.join().unwrap();
        assert!(succeeded && connected, "holiday default client must use the isolated HTTPS proxy and verified TLS; connected={connected}, status={}\n{}\n{}", output.status, String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    }

    // 验证地址校验拒绝非 HTTPS、含凭据、查询参数或片段的输入。
    #[test]
    fn holiday_transport_rejects_unsafe_urls() {
        for input in ["http://example.org/a", "https://user:secret@example.org/a", "https://example.org/a?token=secret", "https://example.org/a#secret"] {
            assert_eq!(validate_url(&Url::parse(input).unwrap()).unwrap_err(), "HOLIDAY_INVALID_URL");
        }
        assert!(validate_url(&Url::parse("https://example.org/holidays.json").unwrap()).is_ok());
    }

    // 检查下载结果保留原始正文，序列化时以 contentType 返回响应类型。
    #[tokio::test]
    async fn holiday_transport_returns_body_and_camel_case_type() {
        let result = fixture(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec()).await.unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(), serde_json::json!({"body":"{}", "contentType":"application/json"}));
    }

    // 确认即使初始地址合法，不符合条件的重定向目标也会被拦截。
    #[tokio::test]
    async fn holiday_transport_rejects_unsafe_redirects() {
        for location in ["http://example.org/a", "https://user:secret@example.org/a", "https://example.org/a?token=secret", "https://example.org/a#secret"] {
            let response = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            assert_eq!(fixture(response.into_bytes()).await.unwrap_err(), "HOLIDAY_UNSAFE_REDIRECT");
        }
    }

    // 使用重复跳转的本机响应验证下载不会超过重定向次数上限。
    #[tokio::test]
    async fn holiday_transport_limits_redirect_hops() {
        let response = b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        let (url, cert, worker) = https_server(response, MAX_REDIRECTS + 1);
        let client = client_builder().no_proxy().add_root_certificate(cert).build().unwrap();
        assert_eq!(download(&client, url).await.unwrap_err(), "HOLIDAY_TOO_MANY_REDIRECTS");
        worker.join().unwrap();
    }

    // 检查下载允许恰好达到字节上限的正文，并拒绝非 UTF-8 内容。
    #[tokio::test]
    async fn holiday_transport_accepts_exact_limit_and_rejects_invalid_utf8() {
        let mut response = format!("HTTP/1.1 200 OK\r\nContent-Length: {MAX_BODY_BYTES}\r\nConnection: close\r\n\r\n").into_bytes();
        response.resize(response.len() + MAX_BODY_BYTES, b'x');
        assert_eq!(fixture(response).await.unwrap().body.len(), MAX_BODY_BYTES);
        let mut invalid = b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\n".to_vec();
        invalid.push(0xff);
        assert_eq!(fixture(invalid).await.unwrap_err(), "HOLIDAY_INVALID_UTF8");
    }

    // 验证分块响应按实际累计字节数限流，不依赖服务器声明长度。
    #[tokio::test]
    async fn holiday_transport_bounds_actual_chunked_bytes() {
        let mut response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        // 每个数据块都很小，只有累计大小才会超过上限。
        for _ in 0..=MAX_BODY_BYTES / 1024 {
            response.extend_from_slice(b"400\r\n");
            response.extend_from_slice(&[b'x'; 1024]);
            response.extend_from_slice(b"\r\n");
        }
        response.extend_from_slice(b"0\r\n\r\n");
        assert_eq!(fixture(response).await.unwrap_err(), "HOLIDAY_RESPONSE_TOO_LARGE");
    }

    // 验证服务器错误和声明的大小超限会返回不同错误码。
    #[tokio::test]
    async fn holiday_transport_classifies_status_and_declared_size() {
        assert_eq!(fixture(b"HTTP/1.1 503 Unavailable\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret".to_vec()).await.unwrap_err(), "HOLIDAY_HTTP_503");
        let response = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", MAX_BODY_BYTES + 1);
        assert_eq!(fixture(response.into_bytes()).await.unwrap_err(), "HOLIDAY_RESPONSE_TOO_LARGE");
    }

    // 确认 TLS 校验失败与请求超时分别返回不含来源地址的错误码。
    #[tokio::test]
    async fn holiday_transport_classifies_tls_and_timeout_without_url_leaks() {
        let (url, _, worker) = https_server(Vec::new(), 1);
        let client = client_builder().no_proxy().build().unwrap();
        assert_eq!(download(&client, url).await.unwrap_err(), "HOLIDAY_TLS_OR_CONNECTION_ERROR");
        worker.join().unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://127.0.0.1:{}/secret", listener.local_addr().unwrap().port());
        // 监听器保持开启但不进行 TLS 握手，因此客户端会在本机超时。
        let client = client_builder().no_proxy().timeout(Duration::from_millis(50)).connect_timeout(Duration::from_millis(50)).build().unwrap();
        let error = client.get(url).send().await.unwrap_err();
        assert_eq!(transport_error(error), "HOLIDAY_TIMEOUT");
    }
}
