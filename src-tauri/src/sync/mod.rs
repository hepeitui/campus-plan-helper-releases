// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地记录包快照、历史格式迁移及因果版本的冲突判断。
pub mod snapshot;
pub mod merge;

// 要求规范的小写连字符 UUID，并拒绝全零值。
pub(crate) fn canonical_uuid(value:&str)->Result<uuid::Uuid,&'static str> {
    let id=uuid::Uuid::parse_str(value).map_err(|_|"INVALID_REMOTE_PATH")?;
    if id.hyphenated().encode_lower(&mut uuid::Uuid::encode_buffer())!=value || id.is_nil() {return Err("INVALID_REMOTE_PATH");}
    Ok(id)
}
