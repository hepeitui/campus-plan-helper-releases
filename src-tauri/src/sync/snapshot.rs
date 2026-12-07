// SPDX-License-Identifier: AGPL-3.0-or-later
// 可迁移工作区快照：校验格式、实体身份和版本集合，并规范化历史实体表示。
// 从工作区导出业务版本而非设备私密设置，迁移保留原身份、墓碑及并发关系。
use crate::{local_store::{validation, StoreError},model::{EntityKind,Version,Workspace}};
use serde::{Deserialize,Serialize};
use std::collections::BTreeSet;
use super::remote_store::canonical_uuid;

/// Only logical business entities cross this seam. Local revisions, identity,
/// settings, source captures, notification receipts and credentials have no slot.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct SnapshotEntity {pub id:String,pub kind:EntityKind,pub versions:Vec<Version>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(try_from="SnapshotBody")]
pub struct SyncSnapshot {
    format:u8,
    #[serde(rename="workspaceId")]
    workspace_id:String,
    entities:Vec<SnapshotEntity>,
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct SnapshotBody {format:u8,workspace_id:String,entities:Vec<SnapshotEntity>}
impl TryFrom<SnapshotBody> for SyncSnapshot {
    type Error=StoreError;
    fn try_from(body:SnapshotBody)->Result<Self,Self::Error> {
        let mut snapshot=Self{format:body.format,workspace_id:body.workspace_id,entities:body.entities};
        snapshot.validate()?;
        for entity in &mut snapshot.entities { canonicalize_entity(entity)?; }
        snapshot.format=4;
        snapshot.validate()?;
        Ok(snapshot)
    }
}
impl SyncSnapshot {
    pub fn from_workspace(workspace:&Workspace)->Result<Self,StoreError> {
        let mut entities:Vec<_>=workspace.entities.iter().map(|entity|SnapshotEntity{id:entity.id.clone(),kind:entity.kind.clone(),versions:entity.versions.clone()}).collect();
        for entity in &mut entities { canonicalize_entity(entity)?; }
        let snapshot=Self{format:4,workspace_id:workspace.workspace_id.clone(),entities};
        snapshot.validate()?;
        Ok(snapshot)
    }
    pub fn workspace_id(&self)->&str {&self.workspace_id}
    pub fn entities(&self)->&[SnapshotEntity] {&self.entities}
    pub fn includes_xxt(&self)->bool {
        !self.xxt_ids().is_empty()
    }
    fn xxt_ids(&self)->BTreeSet<String> {
        let mut excluded=BTreeSet::new();
        for entity in &self.entities {
            // Native source IDs also identify tombstones whose payload is gone.
            if entity.id.starts_with("xxt-") || entity.versions.iter().any(|v|v.payload.as_ref().is_some_and(|p| {
                p["sourceId"].as_str().is_some_and(|id|id.starts_with("xxt-"))
                || p["source"]=="xxt" || p["platform"]=="xxt"
                || p["legacyEventType"]=="xxt" || p["eventType"]=="xxt"
            })) {excluded.insert(entity.id.clone());}
            if entity.kind==EntityKind::SourceBinding && entity.versions.iter().any(|v|v.payload.as_ref().is_some_and(|p|p["platform"]=="xxt")) {
                excluded.insert(entity.id.clone());
                // Every concurrent head may refer to a different task.
                for version in &entity.versions {
                    if let Some(id)=version.payload.as_ref().and_then(|p|p["entityId"].as_str()) {excluded.insert(id.to_owned());}
                }
            }
        }
        for entity in &self.entities {
            if entity.kind==EntityKind::Task && entity.versions.iter().any(|v|v.payload.as_ref().and_then(|p|p["sourceId"].as_str()).is_some_and(|id|excluded.contains(id))) {excluded.insert(entity.id.clone());}
        }
        excluded
    }
    pub fn without_xxt(&self)->Self { self.excluding_xxt(self.xxt_ids()) }
    /// Local provenance also protects incoming tombstones with no payload.
    pub fn without_xxt_related_to(&self,local:&Self)->Self {
        let mut excluded=self.xxt_ids();excluded.extend(local.xxt_ids());
        self.excluding_xxt(excluded)
    }
    fn excluding_xxt(&self,excluded:BTreeSet<String>)->Self {
        Self{format:self.format,workspace_id:self.workspace_id.clone(),entities:self.entities.iter().filter(|e|!excluded.contains(&e.id)).cloned().collect()}
    }
    /// Generic editor IPC cannot manufacture or retarget learning provenance.
    pub fn permits_local_edit(&self,command:&crate::model::Command)->bool {
        let excluded=self.xxt_ids();
        let prior=self.entities.iter().find(|e|e.id==command.id);
        let linked=command.payload.as_ref().and_then(|p|p["sourceId"].as_str()).is_some_and(|id|excluded.contains(id)||id.starts_with("xxt-"));
        let marked=command.id.starts_with("xxt-")
            || command.payload.as_ref().is_some_and(|p|p["platform"]=="xxt"||p["source"]=="xxt"||p["eventType"]=="xxt"||p["legacyEventType"]=="xxt") || linked;
        if !excluded.contains(&command.id) {return !marked;}
        let Some(prior)=prior.filter(|e|e.kind==command.kind) else{return false};
        if command.deleted {return true;}
        if prior.kind==EntityKind::SourceBinding {return prior.versions.iter().any(|v|!v.deleted&&v.payload==command.payload);}
        let source=command.payload.as_ref().and_then(|p|p["sourceId"].as_str());
        prior.versions.iter().filter_map(|v|v.payload.as_ref()).any(|p|p["sourceId"].as_str()==source)
            && command.payload.as_ref().is_none_or(|p|p["platform"].is_null()&&p["source"].is_null())
    }
    pub fn validate(&self)->Result<(),StoreError> {
        let invalid=||StoreError::InvalidPayload;
        if !matches!(self.format,1|2|3|4) || canonical_uuid(&self.workspace_id).is_err() {return Err(invalid());}
        let mut ids=BTreeSet::new();
        let mut versions=BTreeSet::new();
        for entity in &self.entities {
            if (self.format>=2 && entity.kind==EntityKind::Event) || (self.format<3 && entity.kind==EntityKind::Schedule) || (self.format<4 && entity.kind==EntityKind::Observance) { return Err(invalid()); }
            if !ids.insert(&entity.id) || entity.versions.is_empty() {return Err(invalid());}
            let mut clocks=BTreeSet::new();
            for version in &entity.versions {
                if !clocks.insert(&version.clock) {return Err(invalid());}
                let (device,seq)=version.version_id.rsplit_once(':').ok_or_else(invalid)?;
                let sequence=seq.parse::<u64>().map_err(|_|invalid())?;
                if canonical_uuid(device).is_err() || sequence==0 || sequence>9_007_199_254_740_991 || sequence.to_string()!=seq || version.clock.get(device)!=Some(&sequence) {return Err(invalid());}
                for (device,count) in &version.clock {
                    if canonical_uuid(device).is_err() || *count>9_007_199_254_740_991 {return Err(invalid());}
                }
                if !versions.insert(&version.version_id) {return Err(invalid());}
                validation::validate_payload(&entity.id,&entity.kind,version.deleted,version.payload.as_ref())?;
            }
        }
        Ok(())
    }
}

/// A deterministic order embedding, not a join: every old device component gets
/// a migration component with the same count. Dominance and concurrency survive,
/// including tombstones; each successor strictly dominates its original head.
pub(crate) fn canonicalize_entity(entity:&mut SnapshotEntity)->Result<(),StoreError> {
    if entity.kind!=EntityKind::Event { return Ok(()); }
    use sha2::{Digest,Sha256};
    let migration_device=|device:&str| {
        let digest=Sha256::digest(format!("campus-planner/event-to-task/v1/{device}").as_bytes());
        let mut bytes=[0u8;16]; bytes.copy_from_slice(&digest[..16]);
        bytes[6]=(bytes[6]&15)|0x50; bytes[8]=(bytes[8]&63)|0x80;
        uuid::Uuid::from_bytes(bytes).to_string()
    };
    for version in &mut entity.versions {
        validation::validate_payload(&entity.id,&EntityKind::Event,version.deleted,version.payload.as_ref())?;
        let (author,sequence)=version.version_id.rsplit_once(':').ok_or(StoreError::InvalidPayload)?;
        let successor=format!("{}:{sequence}",migration_device(author));
        let additions:Vec<_>=version.clock.iter().map(|(device,count)|(migration_device(device),*count)).collect();
        for (device,count) in additions { let entry=version.clock.entry(device).or_default(); *entry=(*entry).max(count); }
        version.version_id=successor;
        if let Some(payload)=version.payload.as_mut().and_then(serde_json::Value::as_object_mut) {
            if let Some(end)=payload.remove("end") {payload.insert("due".into(),end);}
            if let Some(kind)=payload.remove("eventType") {payload.insert("legacyEventType".into(),kind);}
            payload.insert("status".into(),serde_json::json!("todo"));
        }
        validation::validate_payload(&entity.id,&EntityKind::Task,version.deleted,version.payload.as_ref())?;
    }
    entity.kind=EntityKind::Task;
    Ok(())
}

#[cfg(test)]
mod migration_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn legacy_heads_are_canonical_and_deterministic_without_resolving_conflicts() {
        let input=json!({"format":1,"workspaceId":"11111111-1111-4111-8111-111111111111","entities":[{
            "id":"legacy","kind":"event","versions":[
                {"versionId":"22222222-2222-4222-8222-222222222222:2","clock":{"22222222-2222-4222-8222-222222222222":2,"33333333-3333-4333-8333-333333333333":1},"deleted":false,"payload":{"title":"旧日程","date":"2026-01-31","location":"A","eventType":"exam"}},
                {"versionId":"33333333-3333-4333-8333-333333333333:2","clock":{"22222222-2222-4222-8222-222222222222":1,"33333333-3333-4333-8333-333333333333":2},"deleted":true,"payload":null}
            ]}]});
        let first:SyncSnapshot=serde_json::from_value(input.clone()).unwrap();
        let second:SyncSnapshot=serde_json::from_value(input).unwrap();
        assert_eq!(first.entities()[0].kind,EntityKind::Task);
        assert_eq!(first.entities()[0].versions.len(),2);
        assert_eq!(serde_json::to_value(&first).unwrap(),serde_json::to_value(second).unwrap());
        assert_eq!(first.entities()[0].versions[0].payload.as_ref().unwrap()["legacyEventType"],"exam");
        assert!(first.entities()[0].versions[0].payload.as_ref().unwrap().get("due").is_none());
        assert!(crate::sync::merge::conflicted(&first.entities()[0].versions));
    }
    #[test]
    fn input_versions_are_validated_before_normalizing_to_four() {
        let workspace="11111111-1111-4111-8111-111111111111";
        let device="22222222-2222-4222-8222-222222222222";
        let schedule=json!({"id":"personal","kind":"schedule","versions":[{
            "versionId":format!("{device}:1"),"clock":{(device):1},"deleted":false,
            "payload":{"id":"personal","title":"占用","start":"2026-12-01T23:30:00+08:00","end":"2026-12-02T00:30:00+08:00","reminders":[{"minutesBefore":10}]}
        }]});
        for format in [1,2,3,4,5] {
            let input=json!({"format":format,"workspaceId":workspace,"entities":[schedule.clone()]});
            let result=serde_json::from_value::<SyncSnapshot>(input);
            if matches!(format,3|4) {
                let snapshot=result.unwrap();
                assert_eq!(serde_json::to_value(snapshot).unwrap()["entities"][0],schedule);
            } else {assert!(result.is_err());}
        }
        for format in [1,2,3,4] {
            let input=json!({"format":format,"workspaceId":workspace,"entities":[]});
            assert_eq!(serde_json::to_value(serde_json::from_value::<SyncSnapshot>(input).unwrap()).unwrap()["format"],4);
        }
        for format in [0,5,255] {
            assert!(serde_json::from_value::<SyncSnapshot>(json!({"format":format,"workspaceId":workspace,"entities":[]})).is_err());
        }
        for format in [2,3,4] {
            let input=json!({"format":format,"workspaceId":workspace,"entities":[{"id":"old","kind":"event","versions":[{
                "versionId":format!("{device}:1"),"clock":{(device):1},"deleted":true,"payload":null
            }]}]});
            assert!(serde_json::from_value::<SyncSnapshot>(input).is_err());
        }
        let unknown=json!({"format":3,"workspaceId":workspace,"entities":[{"id":"unknown","kind":"future_kind","versions":[]}]});
        assert!(serde_json::from_value::<SyncSnapshot>(unknown).is_err());
    }
}
