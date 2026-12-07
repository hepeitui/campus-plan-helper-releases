// SPDX-License-Identifier: AGPL-3.0-or-later
// 快照复制的存储实现：维护版本指纹，执行预览合并、完整替换与历史实体迁移。
// 在事务中校验版本身份和因果计数，保留墓碑及冲突头，避免旧快照复活已删除记录。
use super::*;
use crate::sync::{snapshot::SyncSnapshot,merge::merge_heads};
pub(super) const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS version_fingerprints(version_id TEXT PRIMARY KEY,entity_id TEXT NOT NULL,kind TEXT NOT NULL,clock TEXT NOT NULL,deleted INTEGER NOT NULL,payload_hash TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS remote_cache(path TEXT PRIMARY KEY,etag TEXT);
CREATE TABLE IF NOT EXISTS sync_header(singleton INTEGER PRIMARY KEY CHECK(singleton=1),generation INTEGER NOT NULL,bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS sync_failure(singleton INTEGER PRIMARY KEY CHECK(singleton=1),category TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS legacy_event_versions(version_id TEXT PRIMARY KEY,entity_id TEXT NOT NULL,clock TEXT NOT NULL,deleted INTEGER NOT NULL,payload TEXT);
";
async fn fingerprint(tx:&mut Transaction<'_,Sqlite>,id:&str,kind:&str,v:&Version)->Result<()> {
    let clock=serde_json::to_string(&v.clock)?;
    let hash=format!("{:x}",Sha256::digest(serde_json::to_vec(&v.payload)?));
    if let Some(row)=sqlx::query("SELECT * FROM version_fingerprints WHERE version_id=?").bind(&v.version_id).fetch_optional(&mut **tx).await? {
        if row.get::<String,_>("entity_id")!=id || row.get::<String,_>("kind")!=kind || row.get::<String,_>("clock")!=clock || row.get::<bool,_>("deleted")!=v.deleted || row.get::<String,_>("payload_hash")!=hash {return Err(StoreError::ProtocolCorruption);}
    } else {
        // Equal clocks with a different identity are corrupt even after pruning.
        let rows=sqlx::query("SELECT clock FROM version_fingerprints WHERE entity_id=?").bind(id).fetch_all(&mut **tx).await?;
        for row in rows {let previous:BTreeMap<String,u64>=serde_json::from_str(&row.get::<String,_>("clock"))?; if previous.iter().all(|(d,n)|*n==v.clock.get(d).copied().unwrap_or(0)) && v.clock.iter().all(|(d,n)|*n==previous.get(d).copied().unwrap_or(0)) {return Err(StoreError::ProtocolCorruption);}}
        sqlx::query("INSERT INTO version_fingerprints VALUES(?,?,?,?,?,?)").bind(&v.version_id).bind(id).bind(kind).bind(clock).bind(v.deleted).bind(hash).execute(&mut **tx).await?;
    }
    Ok(())
}
pub(super) async fn seed_fingerprints(tx:&mut Transaction<'_,Sqlite>)->Result<()> {
    let rows=sqlx::query("SELECT v.*,e.kind FROM entity_versions v JOIN entities e ON e.id=v.entity_id LEFT JOIN version_fingerprints f ON f.version_id=v.version_id WHERE f.version_id IS NULL").fetch_all(&mut **tx).await?;
    for r in rows {let payload:Option<String>=r.get("payload"); let v=Version{version_id:r.get("version_id"),clock:serde_json::from_str(&r.get::<String,_>("clock"))?,deleted:r.get("deleted"),payload:payload.map(|s|serde_json::from_str(&s)).transpose()?}; fingerprint(tx,&r.get::<String,_>("entity_id"),&r.get::<String,_>("kind"),&v).await?;}
    Ok(())
}

pub(super) async fn migrate_events(tx:&mut Transaction<'_,Sqlite>)->Result<()> {
    use crate::sync::snapshot::{SnapshotEntity,canonicalize_entity};
    let rows=sqlx::query("SELECT id,revision FROM entities WHERE kind='\"event\"' ORDER BY id").fetch_all(&mut **tx).await?;
    let changed=!rows.is_empty();
    for row in rows {
        let id:String=row.get("id");
        let revision:i64=row.get("revision");
        if revision as u64>=MAX_SAFE {return Err(StoreError::SequenceExhausted);}
        let heads=sqlx::query("SELECT * FROM entity_versions WHERE entity_id=? ORDER BY version_id").bind(&id).fetch_all(&mut **tx).await?;
        let mut entity=SnapshotEntity{id:id.clone(),kind:EntityKind::Event,versions:Vec::new()};
        for head in heads {
            let payload:Option<String>=head.get("payload");
            entity.versions.push(Version{version_id:head.get("version_id"),clock:serde_json::from_str(&head.get::<String,_>("clock"))?,deleted:head.get("deleted"),payload:payload.map(|value|serde_json::from_str(&value)).transpose()?});
        }
        sqlx::query("INSERT OR IGNORE INTO legacy_event_versions SELECT version_id,entity_id,clock,deleted,payload FROM entity_versions WHERE entity_id=?").bind(&id).execute(&mut **tx).await?;
        canonicalize_entity(&mut entity)?;
        sqlx::query("DELETE FROM entity_versions WHERE entity_id=?").bind(&id).execute(&mut **tx).await?;
        sqlx::query("UPDATE entities SET kind='\"task\"',revision=revision+1 WHERE id=?").bind(&id).execute(&mut **tx).await?;
        for version in entity.versions {
            fingerprint(tx,&id,"\"task\"",&version).await?;
            sqlx::query("INSERT INTO entity_versions VALUES(?,?,?,?,?)").bind(&version.version_id).bind(&id).bind(serde_json::to_string(&version.clock)?).bind(version.deleted).bind(version.payload.as_ref().map(serde_json::to_string).transpose()?).execute(&mut **tx).await?;
        }
        sqlx::query("INSERT INTO outbox(kind,entity_id,workspace_revision) SELECT 'rebuild_reminders',?,revision+1 FROM metadata WHERE singleton=1").bind(&id).execute(&mut **tx).await?;
    }
    if changed {
        let revision:i64=sqlx::query_scalar("SELECT revision FROM metadata WHERE singleton=1").fetch_one(&mut **tx).await?;
        if revision as u64>=MAX_SAFE {return Err(StoreError::SequenceExhausted);}
        sqlx::query("UPDATE metadata SET revision=revision+1,dirty=1 WHERE singleton=1").execute(&mut **tx).await?;
    }
    // Cached encrypted format-1 uploads must never escape after cutover.
    sqlx::query("DELETE FROM pending_uploads").execute(&mut **tx).await?;
    sqlx::query("DELETE FROM remote_cache").execute(&mut **tx).await?;
    Ok(())
}
impl LocalStore {
    pub async fn merge_snapshots(&self,snapshots:&[SyncSnapshot])->Result<Workspace> {
        self.merge_guarded(snapshots,None).await
    }
    pub async fn merge_preview(&self,snapshots:&[SyncSnapshot],revision:u64)->Result<Workspace> {
        self.merge_guarded(snapshots,Some(revision)).await
    }
    async fn merge_guarded(&self,snapshots:&[SyncSnapshot],revision:Option<u64>)->Result<Workspace> {
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let old=self.read(&mut tx).await?;
        if revision.is_some_and(|revision|revision!=old.workspace_revision) {return Err(StoreError::PreviewStale);}
        let mut entities:BTreeMap<String,Entity>=old.entities.iter().cloned().map(|e|(e.id.clone(),e)).collect();
        for snapshot in snapshots {
            snapshot.validate()?;
            if snapshot.workspace_id()!=self.workspace_id {return Err(StoreError::WorkspaceMismatch);}
            for incoming in snapshot.entities() {
                let kind=serde_json::to_string(&incoming.kind)?;
                for v in &incoming.versions {fingerprint(&mut tx,&incoming.id,&kind,v).await?;}
                let entity=entities.entry(incoming.id.clone()).or_insert_with(||Entity{id:incoming.id.clone(),kind:incoming.kind.clone(),revision:0,versions:vec![]});
                if serde_json::to_string(&entity.kind)?!=kind {return Err(StoreError::ProtocolCorruption);}
                entity.versions=merge_heads(&entity.versions,&incoming.versions)?;
            }
        }
        let mut changed=Vec::new();
        for entity in entities.values() {
            let previous=old.entities.iter().find(|e|e.id==entity.id);
            if previous.is_some_and(|e|serde_json::to_value(&e.versions).ok()==serde_json::to_value(&entity.versions).ok()) {continue;}
            let revision=previous.map(|e|e.revision).unwrap_or(0);
            if revision>=MAX_SAFE || old.workspace_revision>=MAX_SAFE {return Err(StoreError::SequenceExhausted);}
            sqlx::query("INSERT INTO entities VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision").bind(&entity.id).bind(serde_json::to_string(&entity.kind)?).bind((revision+1) as i64).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM entity_versions WHERE entity_id=?").bind(&entity.id).execute(&mut *tx).await?;
            for v in &entity.versions {sqlx::query("INSERT INTO entity_versions VALUES(?,?,?,?,?)").bind(&v.version_id).bind(&entity.id).bind(serde_json::to_string(&v.clock)?).bind(v.deleted).bind(v.payload.as_ref().map(serde_json::to_string).transpose()?).execute(&mut *tx).await?;}
            if crate::sync::merge::conflicted(&entity.versions) {
                let event=format!("sync-conflict:{}:{}",entity.id,old.workspace_revision+1);
                sqlx::query("INSERT OR IGNORE INTO notification_events VALUES(?,?,'sync_conflict',?)").bind(event).bind(&entity.id).bind(serde_json::json!({"entityId":entity.id}).to_string()).execute(&mut *tx).await?;
            }
            changed.push(entity.id.clone());
        }
        if !changed.is_empty() {
            let observed=entities.values().flat_map(|e|e.versions.iter()).filter_map(|v|v.clock.get(&old.device_id)).copied().max().unwrap_or(0);
            sqlx::query("UPDATE metadata SET revision=revision+1,dirty=1,sequence=MAX(sequence,?) WHERE singleton=1").bind(observed as i64).execute(&mut *tx).await?;
            for id in changed {sqlx::query("INSERT INTO outbox(kind,entity_id,workspace_revision) VALUES('rebuild_reminders',?,?)").bind(id).bind((old.workspace_revision+1) as i64).execute(&mut *tx).await?;}
        }
        let conflicts=entities.values().filter(|e|crate::sync::merge::conflicted(&e.versions)).count();
        sqlx::query("UPDATE integration_settings SET conflicts=?,downloaded=downloaded+? WHERE singleton=1").bind(conflicts as i64).bind(snapshots.len() as i64).execute(&mut *tx).await?;
        let result=self.read(&mut tx).await?;tx.commit().await?;Ok(result)
    }
}
