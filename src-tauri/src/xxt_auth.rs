// 学习通认证专用客户端：通过官方 HTTPS 密码登录流程取得会话并核验账号身份。
// 与只读采集请求隔离，凭据及 Cookie 留在原生端，验证码或额外认证不被绕过。
//! 学习通的常规登录支持手机号或学习通号，与只读请求隔离。
use std::{sync::Arc, time::Duration};
use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use zeroize::Zeroizing;
use crate::xxt_client::XxtClient;

const LOGIN: &str = "https://passport2.chaoxing.com/login?loginType=4&newversion=true";
const SUBMIT: &str = "https://passport2.chaoxing.com/fanyalogin";
const KEY: &[u8; 16] = b"u2oh6Vu^HWe4_AES";
const VERIFY: &str = "XXT_LOGIN_VERIFY: 学习通要求本人验证，请通过官方 App 完成验证码、风险验证或双重验证后再试";
const UPDATE: &str = "XXT_LOGIN_UPDATE: 学习通要求修改密码或完善资料，请通过官方 App 本人处理后更新本机凭据";
const REJECTED: &str = "XXT_LOGIN_REJECTED: 学习通账号或密码被拒绝，请更新本机登录凭据";
const UNKNOWN: &str = "XXT_LOGIN_UNKNOWN: 学习通登录响应无法安全确认，请通过官方 App 检查账号后再试";
const NETWORK: &str = "XXT_LOGIN_NETWORK: 学习通登录网络或服务器异常，请稍后再试";
const LIMIT: usize = 1024 * 1024;

// 只有明确标记为需要重新登录的错误才表示学习通会话已过期。
pub fn is_auth_expired(error: &str) -> bool {
    error.starts_with("XXT_AUTH_REQUIRED:")
}

// 按官方登录表单的要求编码账号或密码，临时缓冲区用完后清零。
fn encrypt(input: &str) -> Zeroizing<String> {
    let bytes = Zeroizing::new(cbc::Encryptor::<aes::Aes128>::new(KEY.into(), KEY.into()).encrypt_padded_vec_mut::<Pkcs7>(input.as_bytes()));
    Zeroizing::new(STANDARD.encode(bytes.as_slice()))
}

// 判断登录响应中的验证或密码更新标志是否启用。
fn active(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false)) && value.as_str() != Some("") && value.as_str() != Some("0") && value.as_u64() != Some(0)
}
// 识别要求本人完成额外验证的提示文字。
fn verification_text(text: &str) -> bool {
    ["验证码", "风险验证", "安全验证", "二次验证", "双重验证", "antispiderShowVerify", "twoFactorLoginPCUrl"].iter().any(|word| text.contains(word))
}
// 先检查额外验证或密码更新要求，再判断登录是否成功。
fn login_result(value: &Value) -> Result<(), String> {
    if value.get("containTwoFactorLogin").is_some_and(|flag| flag.as_bool() != Some(false)) { return Err(VERIFY.into()); }
    for field in ["twoFactorLoginPCUrl", "needVcode", "validate", "captcha", "doubleFactorLogin"] {
        if value.get(field).is_some_and(active) { return Err(VERIFY.into()); }
    }
    if value.get("weakpwd").is_some_and(active) || value.get("passwordTimeout").is_some_and(active) { return Err(UPDATE.into()); }
    let messages = ["msg", "msg2", "mes"].map(|key| value.get(key).and_then(Value::as_str).unwrap_or(""));
    if messages.iter().any(|message| verification_text(message)) { return Err(VERIFY.into()); }
    if messages.iter().any(|message| message.contains("weakpwd") || message.contains("弱密码") || message.contains("修改密码")) { return Err(UPDATE.into()); }
    if let Some(url) = value.get("url").and_then(Value::as_str) {
        let decoded = percent_encoding::percent_decode_str(url).decode_utf8_lossy();
        if ["twoFactor", "captcha", "antispider", "risk"].iter().any(|term| decoded.contains(term)) { return Err(VERIFY.into()); }
        if ["weakpwd", "passwordTimeout"].iter().any(|term| decoded.contains(term)) { return Err(UPDATE.into()); }
    }
    match value.get("status").and_then(Value::as_bool) {
        Some(true) => Ok(()),
        Some(false) if messages.iter().any(|message| ["密码错误", "用户名或密码错误", "账号或密码错误"].iter().any(|term| message.contains(term))) => Err(REJECTED.into()),
        _ => Err(UNKNOWN.into()),
    }
}

// 只接受已知的普通密码登录页面，遇到额外验证或不支持的表单就停止。
fn check_login_page(body: &str) -> Result<(), String> {
    let document = scraper::Html::parse_document(body);
    let selector = scraper::Selector::parse("input").map_err(|_| UNKNOWN)?;
    let mut ordinary = false;
    let mut encrypted = false;
    for input in document.select(&selector) {
        let element = input.value();
        let id = element.attr("id").or_else(|| element.attr("name")).unwrap_or("");
        let value = element.attr("value").unwrap_or("");
        match id {
            "needVcode" | "doubleFactorLogin" | "containTwoFactorLogin" | "twoFactorLoginPCUrl" if !matches!(value, "" | "0" | "false") => return Err(VERIFY.into()),
            "weakpwd" | "passwordTimeout" if !matches!(value, "" | "0" | "false") => return Err(UPDATE.into()),
            "fid" if value == "-1" => ordinary = true,
            "fid" if !value.is_empty() => return Err(UNKNOWN.into()),
            "t" if value != "true" => return Err(UNKNOWN.into()),
            "t" if value == "true" => encrypted = true,
            "forbidotherlogin" | "independentId" if !matches!(value, "" | "0") => return Err(UNKNOWN.into()),
            _ => {},
        }
    }
    // 静态登录页中未启用的脚本也可能提到验证码。只有验证界面的标记、
    // 已启用的隐藏标志或实际的验证页面才会阻止使用这个公开页面。
    if body.contains("antispiderShowVerify") || (!ordinary && (body.contains("twoFactorLoginPCUrl") || verification_text(body))) { return Err(VERIFY.into()); }
    if !ordinary || !encrypted { return Err(UNKNOWN.into()); }
    Ok(())
}

// 只读取成功的登录响应，限制正文大小，并让临时正文在释放时清零。
async fn body(mut response: reqwest::Response) -> Result<Zeroizing<String>, String> {
    if !response.status().is_success() { return Err(NETWORK.into()); }
    if response.content_length().is_some_and(|size| size > LIMIT as u64) { return Err(UNKNOWN.into()); }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > LIMIT { return Err(UNKNOWN.into()); }
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(bytes.as_slice()).map_err(|_| UNKNOWN)?;
    Ok(Zeroizing::new(text.to_owned()))
}

// 通过官方 HTTPS 表单登录，将新会话交给只读客户端，账号身份由后续读取核验。
pub async fn password_login(account: &str, password: &str) -> Result<XxtClient, String> {
    let account = account.trim();
    if account.is_empty() || password.is_empty() { return Err("XXT_LOGIN_REJECTED: 请输入学习通手机号/超星号和学习通密码".into()); }
    let jar = Arc::new(reqwest::cookie::Jar::default());
    let client = reqwest::Client::builder().cookie_provider(jar.clone())
        .redirect(reqwest::redirect::Policy::none()).https_only(true)
        .timeout(Duration::from_secs(20)).user_agent("Mozilla/5.0 CampusPlanner/0.1")
        .build().map_err(|_| NETWORK)?;
    tokio::time::timeout(Duration::from_secs(45), async {
        let page = body(client.get(LOGIN).send().await.map_err(|_| NETWORK)?).await?;
        check_login_page(&page)?;
        let uname = encrypt(account);
        let encrypted_password = encrypt(password);
        // refer 的值已经过百分号编码，作为表单字段提交时还会再编码一次。
        let form = [("fid", "-1"), ("uname", uname.as_str()), ("password", encrypted_password.as_str()),
            ("t", "true"), ("refer", "https%3A%2F%2Fi.chaoxing.com"), ("forbidotherlogin", "0"),
            ("doubleFactorLogin", "0"), ("independentId", "0"), ("validate", "")];
        let response = body(client.post(SUBMIT).header(reqwest::header::REFERER, LOGIN).form(&form).send().await.map_err(|_| NETWORK)?).await?;
        let result: Value = serde_json::from_str(&response).map_err(|_| if verification_text(&response) { VERIFY } else { UNKNOWN })?;
        login_result(&result)?;
        // 不访问 result.url，也不把状态或是否存在 Cookie 当作 UID 已核验的依据。
        XxtClient::from_jar(jar).map_err(|_| NETWORK.to_string())
    }).await.map_err(|_| NETWORK.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    // 验证额外认证优先于成功标志，且未知状态不会被当作成功。
    #[test]
    fn password_response_stops_verification_even_on_success() {
        for value in [serde_json::json!({"status":true,"containTwoFactorLogin":true}), serde_json::json!({"status":true,"twoFactorLoginPCUrl":"https://example.test"}), serde_json::json!({"status":false,"msg2":"请输入验证码"})] {
            assert_eq!(login_result(&value).unwrap_err(), VERIFY);
        }
        for flag in [Value::Null, serde_json::json!(0), serde_json::json!("false"), serde_json::json!({})] {
            assert_eq!(login_result(&serde_json::json!({"status":true,"containTwoFactorLogin":flag})).unwrap_err(), VERIFY);
        }
        assert!(login_result(&serde_json::json!({"status":true,"containTwoFactorLogin":false})).is_ok());
        assert_eq!(login_result(&serde_json::json!({"status":false,"msg2":"用户名或密码错误"})).unwrap_err(), REJECTED);
        assert_eq!(login_result(&serde_json::json!({"status":true,"weakpwd":true})).unwrap_err(), UPDATE);
        for status in [serde_json::json!(1), serde_json::json!("true"), Value::Null] { assert!(login_result(&serde_json::json!({"status":status})).is_err()); }
        assert!(login_result(&serde_json::json!({"status":true})).is_ok());
    }
    // 验证登录页面区分启用与未启用的验证标志，且只有会话过期错误要求重新登录。
    #[test]
    fn password_page_stops_active_challenges() {
        assert!(check_login_page(r#"<input id="fid" value="-1"><input id="needVcode" value="1">"#).is_err());
        assert!(check_login_page(r#"<input id="fid" value="-1"><input id="needVcode" value=""><input id="t" value="true">"#).is_ok());
        assert!(!is_auth_expired(VERIFY));
        assert!(!is_auth_expired(NETWORK));
        assert!(is_auth_expired("XXT_AUTH_REQUIRED: 会话过期"));
    }
    // 预期结果由 Node/OpenSSL 使用 AES-128-CBC 独立生成，未使用此处的实现。
    // 用独立的预期结果检查 Unicode 输入和恰好整块的输入能否正确编码。
    #[test]
    fn password_aes_utf8_and_full_block_padding_vectors() {
        assert_eq!(encrypt("学习通🔒").as_str(), "mFtpA6T4DU96hWd8RFKg2g==");
        assert_eq!(encrypt("1234567890abcdef").as_str(), "OOWfT/46rpTn3oYT2GNGairwToL/ok+I3vSjMCsrFhQ=");
    }
}
