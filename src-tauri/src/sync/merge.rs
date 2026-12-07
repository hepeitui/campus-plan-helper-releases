// SPDX-License-Identifier: AGPL-3.0-or-later
// 因果版本合并：比较向量时钟，去除被支配版本并保留并发的极大版本集合。
// 同值并发头不视为内容冲突；同一版本身份出现不一致内容时拒绝合并。
use crate::{local_store::{Result,StoreError},model::Version};
use std::collections::BTreeMap;

pub fn equal_value(a:&Version,b:&Version)->bool {a.deleted==b.deleted && a.payload==b.payload}
pub fn conflicted(heads:&[Version])->bool {heads.first().is_some_and(|first|heads.iter().any(|v|!equal_value(first,v)))}
fn same_clock(a:&Version,b:&Version)->bool {a.clock.iter().all(|(d,n)|*n==b.clock.get(d).copied().unwrap_or(0)) && b.clock.iter().all(|(d,n)|*n==a.clock.get(d).copied().unwrap_or(0))}
fn dominates(a:&Version,b:&Version)->bool { !same_clock(a,b) && b.clock.iter().all(|(d,n)|a.clock.get(d).copied().unwrap_or(0)>=*n) }
/// Deterministic maximal antichain. Equal-value concurrency is retained, not resolved.
pub fn merge_heads(left:&[Version],right:&[Version])->Result<Vec<Version>> {
    let mut versions:BTreeMap<&str,&Version>=BTreeMap::new();
    for v in left.iter().chain(right) {
        if let Some(old)=versions.insert(&v.version_id,v) {if old.clock!=v.clock || !equal_value(old,v) {return Err(StoreError::ProtocolCorruption);}}
    }
    let all:Vec<_>=versions.into_values().collect();
    for (i,a) in all.iter().enumerate() {for b in &all[i+1..] {if same_clock(a,b) {return Err(StoreError::ProtocolCorruption);}}}
    Ok(all.iter().filter(|v|!all.iter().any(|other|dominates(other,v))).map(|v|(**v).clone()).collect())
}
