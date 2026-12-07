// SPDX-License-Identifier: AGPL-3.0-or-later
// 历史工作区封装契约：定义密钥派生、包裹密钥及工作区头部的序列化字段。
// 统一校验规范 UUID；文件仅承载格式模型，不实现远程存储传输。
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn canonical_uuid(value:&str)->Result<Uuid,&'static str> {
    let id=Uuid::parse_str(value).map_err(|_|"INVALID_REMOTE_PATH")?;
    if id.hyphenated().to_string()!=value || id.is_nil() {return Err("INVALID_REMOTE_PATH");}
    Ok(id)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct WorkspaceHeader {
    pub format:u8, pub workspace_id:Uuid, pub kdf:KdfParameters, pub wrapped_key:WrappedKey,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct KdfParameters {pub name:String,pub salt_b64:String,pub memory_ki_b:u32,pub iterations:u32,pub parallelism:u32}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct WrappedKey {pub algorithm:String,pub nonce_b64:String,pub ciphertext_b64:String}
