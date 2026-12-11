// SPDX-License-Identifier: AGPL-3.0-or-later
// 明文记录包编解码：限制大小，校验快照结构，导出时排除学习通数据及凭据。
use crate::sync::snapshot::SyncSnapshot;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use zeroize::Zeroizing;

pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("TRANSFER_FORMAT_INVALID")] Invalid,
    #[error("BACKUP_TOO_LARGE")] TooLarge,
    #[error("LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED")] LegacyEncrypted,
}
pub type Result<T, E = FormatError> = std::result::Result<T, E>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct TransferCredentials { pub username: String, pub password: String }
impl Drop for TransferCredentials {
    // 凭据对象销毁时清零用户名和密码的缓冲区。
    fn drop(&mut self) { use zeroize::Zeroize; self.username.zeroize(); self.password.zeroize(); }
}
impl TransferCredentials {
    // 校验遗留记录包中的用户名和密码不为空且长度合规。
    pub fn validate(&self)->Result<()> {
        if self.username.trim().is_empty() || self.password.is_empty() || self.username.len()>1024 || self.password.len()>16384 { return Err(FormatError::Invalid); }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct TransferBody { pub format:u8, pub snapshot:SyncSnapshot, pub credentials:Option<TransferCredentials> }
impl TransferBody {
    // 判断记录包是否含学习通记录或遗留凭据，供导入预览提示。
    pub fn includes_xxt_information(&self)->bool { self.snapshot.includes_xxt() || self.credentials.is_some() }
}

struct BoundedBody(Zeroizing<Vec<u8>>);
impl Write for BoundedBody {
    // 限制导出正文的大小，使导出的记录包仍可读入。
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BODY_BYTES.saturating_sub(self.0.len()) { return Err(io::Error::other("body limit")); }
        self.0.extend_from_slice(bytes); Ok(bytes.len())
    }
    // 实现写入器的刷新接口；数据只在内存中，无需刷新到外部。
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
// 导出限长的明文 JSON 记录包，不写入学习通记录或登录凭据。
/// 明文记录包：有意采用可直接读取的格式，不加密。
pub fn encode_transfer(snapshot:&SyncSnapshot)->Result<Vec<u8>> {
    snapshot.validate().map_err(|_|FormatError::Invalid)?;
    let snapshot=snapshot.without_xxt();
    let mut body=BoundedBody(Zeroizing::new(Vec::new()));
    #[derive(Serialize)]
    struct Body<'a> { format:u8, snapshot:&'a SyncSnapshot }
    serde_json::to_writer(&mut body,&Body{format:1,snapshot:&snapshot}).map_err(|_|FormatError::TooLarge)?;
    Ok(std::mem::take(&mut *body.0))
}
// 读取明文记录包并校验大小、格式版本、快照及可选的遗留凭据。
pub fn decode_transfer(bytes:&[u8])->Result<TransferBody> {
    if bytes.len()>MAX_BODY_BYTES {return Err(FormatError::TooLarge);}
    if bytes.starts_with(b"CPLBAK01") {return Err(FormatError::LegacyEncrypted);}
    let transfer:TransferBody=serde_json::from_slice(bytes).map_err(|_|FormatError::Invalid)?;
    if transfer.format!=1 {return Err(FormatError::Invalid);}
    transfer.snapshot.validate().map_err(|_|FormatError::Invalid)?;
    if let Some(value)=&transfer.credentials {value.validate()?;}
    Ok(transfer)
}
