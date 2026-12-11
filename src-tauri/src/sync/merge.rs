// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地冲突判断：内容相同的并发头不需要用户解决。
use crate::model::Version;

// 只比较删除状态和业务载荷，不比较版本身份或向量时钟。
pub fn equal_value(a:&Version,b:&Version)->bool {a.deleted==b.deleted && a.payload==b.payload}
// 判断当前版本之间是否有内容冲突；多个内容一致的版本不算冲突。
pub fn conflicted(heads:&[Version])->bool {heads.first().is_some_and(|first|heads.iter().any(|v|!equal_value(first,v)))}
