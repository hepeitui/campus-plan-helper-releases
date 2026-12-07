// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地 SQLite 权威存储：管理身份绑定、模式迁移、实体版本及导入预览的事务提交。
// 通过操作门锁和修订检查拒绝陈旧写入，删除保留墓碑并维护冲突与因果历史。
pub(crate) mod validation;
use crate::model::*;
use sha2::{Digest, Sha256};
use sqlx::{sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions}, Row, Sqlite, SqlitePool, Transaction};
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokio::sync::Mutex;
use uuid::Uuid;
mod cloud;
mod replication;
pub mod reminders;

pub type Result<T, E = StoreError> = std::result::Result<T, E>;
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("LOCAL_EDIT_CONFLICT")] LocalEditConflict,
    #[error("PREVIEW_STALE")] PreviewStale,
    #[error("INVALID_PAYLOAD")] InvalidPayload,
    #[error("DEPENDENCY_CONFLICT")] DependencyConflict,
    #[error("IMPORT_CONFLICT")] ImportConflict,
    #[error("IDENTITY_UNAVAILABLE")] IdentityUnavailable,
    #[error("WORKSPACE_MISMATCH")] WorkspaceMismatch,
    #[error("SEQUENCE_EXHAUSTED")] SequenceExhausted,
    #[error("SYNC_PROTOCOL_CORRUPTION")] ProtocolCorruption,
    #[error("DATABASE: {0}")] Database(#[from] sqlx::Error),
    #[error("SERIALIZATION: {0}")] Serialization(#[from] serde_json::Error),
    #[error("FILESYSTEM: {0}")] Filesystem(#[from] std::io::Error),
}
/// The shell obtains both values from platform secure storage. The binding must
/// be a random secret of at least 32 bytes, unique to this installation/profile.
/// Never restore it or device_id from a business backup.
#[derive(Clone, Debug)]
pub struct Identity { pub device_id: String, pub secure_binding: String }

pub struct LocalStore { pool: SqlitePool, workspace_id: String, pub(crate) gate: Mutex<()> }
const MAX_SAFE: u64 = 9_007_199_254_740_991;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS metadata (singleton INTEGER PRIMARY KEY CHECK(singleton=1), workspace_id TEXT NOT NULL, device_id TEXT NOT NULL, binding_hash TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0, sequence INTEGER NOT NULL DEFAULT 0, dirty INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS entity_versions (version_id TEXT PRIMARY KEY, entity_id TEXT NOT NULL REFERENCES entities(id), clock TEXT NOT NULL, deleted INTEGER NOT NULL, payload TEXT);
CREATE TABLE IF NOT EXISTS import_previews (id TEXT PRIMARY KEY, revision INTEGER NOT NULL, generation TEXT NOT NULL, fingerprint TEXT NOT NULL, input_hash TEXT NOT NULL, commands TEXT NOT NULL, consumed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS import_selection (singleton INTEGER PRIMARY KEY CHECK(singleton=1), generation TEXT NOT NULL, fingerprint TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS notification_events (id TEXT PRIMARY KEY, entity_id TEXT, kind TEXT NOT NULL, payload TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS notification_receipts (event_id TEXT NOT NULL REFERENCES notification_events(id), channel TEXT NOT NULL, PRIMARY KEY(event_id,channel));
CREATE TABLE IF NOT EXISTS outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, entity_id TEXT, workspace_revision INTEGER NOT NULL, processed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS pending_uploads (id TEXT PRIMARY KEY, binding_generation INTEGER NOT NULL, workspace_revision INTEGER NOT NULL, bytes BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS source_mappings (source_id TEXT PRIMARY KEY, entity_id TEXT NOT NULL REFERENCES entities(id), binding TEXT NOT NULL);
";
impl LocalStore {
    // Executor::execute returns a boxed Send future for this concrete SQLite
    // connection. Keep the whole static DDL batch in the opening transaction;
    // RawSql's generic execution future cannot satisfy native command Send bounds.
    async fn execute_schema(tx:&mut Transaction<'_,Sqlite>,schema:&'static str)->Result<()> {
        sqlx::Executor::execute(&mut **tx,schema).await?;
        Ok(())
    }
    pub fn workspace_id(&self)->&str {&self.workspace_id}
    pub async fn open(root: impl AsRef<Path>, workspace_id: &str, identity: Identity) -> Result<Self> {
        if Uuid::parse_str(workspace_id).is_err() { return Err(StoreError::WorkspaceMismatch); }
        if Uuid::parse_str(&identity.device_id).is_err() || identity.secure_binding.len()<32 { return Err(StoreError::IdentityUnavailable); }
        let directory=root.as_ref().join("workspaces").join(workspace_id);
        std::fs::create_dir_all(&directory)?;
        let options=SqliteConnectOptions::new().filename(directory.join("planner.sqlite3")).create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal).foreign_keys(true).busy_timeout(Duration::from_secs(10));
        let pool=SqlitePoolOptions::new().max_connections(1).connect_with(options).await?;
        let mut tx=pool.begin().await?;
        let version:i64=sqlx::query_scalar("PRAGMA user_version").fetch_one(&mut *tx).await?;
        if version>6 { return Err(StoreError::InvalidPayload); }
        if version==0 { Self::execute_schema(&mut tx,SCHEMA).await?; }
        if version<2 {
            Self::execute_schema(&mut tx,cloud::SCHEMA).await?;
            sqlx::query("PRAGMA user_version=2").execute(&mut *tx).await?;
        }
        if version<3 {
            Self::execute_schema(&mut tx,reminders::SCHEMA).await?;
            sqlx::query("PRAGMA user_version=3").execute(&mut *tx).await?;
        }
        Self::execute_schema(&mut tx,replication::SCHEMA).await?;
        replication::seed_fingerprints(&mut tx).await?;
        let binding=format!("{:x}",Sha256::digest(identity.secure_binding.as_bytes()));
        let existing=sqlx::query("SELECT workspace_id,device_id,binding_hash FROM metadata WHERE singleton=1").fetch_optional(&mut *tx).await?;
        if let Some(row)=existing {
            if row.get::<String,_>("workspace_id")!=workspace_id { return Err(StoreError::WorkspaceMismatch); }
            if row.get::<String,_>("binding_hash")!=binding || row.get::<String,_>("device_id")!=identity.device_id {
                // The secure shell's ID is trusted only when its binding matches.
                // A new supplied secure identity is safe; never retain cloned DB identity.
                sqlx::query("UPDATE metadata SET device_id=?,binding_hash=?,sequence=0,dirty=1 WHERE singleton=1")
                    .bind(&identity.device_id).bind(&binding).execute(&mut *tx).await?;
                sqlx::query("DELETE FROM pending_uploads").execute(&mut *tx).await?;
                if row.get::<String,_>("device_id")==identity.device_id {
                    return Err(StoreError::IdentityUnavailable);
                }
            }
        } else {
            sqlx::query("INSERT INTO metadata(singleton,workspace_id,device_id,binding_hash) VALUES(1,?,?,?)")
                .bind(workspace_id).bind(&identity.device_id).bind(binding).execute(&mut *tx).await?;
        }
        if version<4 {
            replication::migrate_events(&mut tx).await?;
            sqlx::query("PRAGMA user_version=4").execute(&mut *tx).await?;
        }
        if version<5 {
            sqlx::query("PRAGMA user_version=5").execute(&mut *tx).await?;
        }
        // Kind is stored as TEXT: reserve the new reader version without rewriting
        // entity IDs, causal heads, revisions, tombstones, or installation identity.
        if version<6 {
            sqlx::query("PRAGMA user_version=6").execute(&mut *tx).await?;
        }
        // Recover the high-water mark once on open; edits then allocate in O(1).
        let clocks=sqlx::query_scalar::<_,String>("SELECT clock FROM entity_versions").fetch_all(&mut *tx).await?;
        let mut observed=0u64;
        for encoded in clocks {
            let clock:BTreeMap<String,u64>=serde_json::from_str(&encoded)?;
            observed=observed.max(clock.get(&identity.device_id).copied().unwrap_or(0));
        }
        if observed>MAX_SAFE { return Err(StoreError::SequenceExhausted); }
        sqlx::query("UPDATE metadata SET sequence=MAX(sequence,?) WHERE singleton=1")
            .bind(observed as i64).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(Self {pool,workspace_id:workspace_id.into(),gate:Mutex::new(())})
    }
    pub async fn close(self) { self.pool.close().await; }
    pub async fn load_workspace(&self, workspace_id: &str) -> Result<Workspace> {
        if workspace_id!=self.workspace_id { return Err(StoreError::WorkspaceMismatch); }
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?; tx.commit().await?; Ok(workspace)
    }
    async fn read(&self,tx:&mut Transaction<'_,Sqlite>)->Result<Workspace> {
        let row=sqlx::query("SELECT revision,device_id FROM metadata WHERE singleton=1").fetch_one(&mut **tx).await?;
        let rows=sqlx::query("SELECT id,kind,revision FROM entities ORDER BY id").fetch_all(&mut **tx).await?;
        let mut entities=Vec::with_capacity(rows.len());
        let all_heads=sqlx::query("SELECT entity_id,version_id,clock,deleted,payload FROM entity_versions ORDER BY entity_id,version_id").fetch_all(&mut **tx).await?;
        let mut grouped:BTreeMap<String,Vec<Version>>=BTreeMap::new();
        for head in all_heads {
            let payload:Option<String>=head.get("payload");
            grouped.entry(head.get("entity_id")).or_default().push(Version {
                version_id:head.get("version_id"),
                clock:serde_json::from_str(&head.get::<String,_>("clock"))?,
                deleted:head.get("deleted"),
                payload:payload.map(|s|serde_json::from_str(&s)).transpose()?,
            });
        }
        for entity in rows {
            let id:String=entity.get("id");
            let versions=grouped.remove(&id).unwrap_or_default();
            entities.push(Entity {id,kind:serde_json::from_str(&entity.get::<String,_>("kind"))?,revision:entity.get::<i64,_>("revision") as u64,versions});
        }
        // Cloud configuration remains on disk solely for old-schema compatibility.
        let xxt_enabled:bool=sqlx::query_scalar("SELECT xxt_enabled FROM integration_settings WHERE singleton=1").fetch_one(&mut **tx).await?;
        Ok(Workspace {workspace_id:self.workspace_id.clone(),workspace_revision:row.get::<i64,_>("revision") as u64,device_id:row.get("device_id"),entities,settings:Settings{cloud_enabled:false,xxt_enabled}})
    }
    pub async fn commit(&self,command:Command,expected_revision:u64)->Result<Workspace> {
        validation::validate(&command)?;
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?;
        validation::validate_transaction(&workspace,std::slice::from_ref(&command))?;
        Self::write(&mut tx,&command,Some(expected_revision)).await?;
        let workspace=self.read(&mut tx).await?; tx.commit().await?; Ok(workspace)
    }
    pub async fn resolve_conflict(&self,command:Command,expected_revision:u64)->Result<Workspace> {
        validation::validate(&command)?;
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?;
        validation::validate_transaction(&workspace,std::slice::from_ref(&command))?;
        Self::write_intent(&mut tx,&command,Some(expected_revision),true).await?;
        let updated=self.read(&mut tx).await?;
        let conflicts=updated.entities.iter().filter(|entity|crate::sync::merge::conflicted(&entity.versions)).count();
        sqlx::query("UPDATE integration_settings SET conflicts=? WHERE singleton=1").bind(conflicts as i64).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(updated)
    }
    async fn write(tx:&mut Transaction<'_,Sqlite>,c:&Command,expected:Option<u64>)->Result<bool> {
        Self::write_intent(tx,c,expected,false).await
    }
    async fn write_intent(tx:&mut Transaction<'_,Sqlite>,c:&Command,expected:Option<u64>,resolve:bool)->Result<bool> {
        let kind=serde_json::to_string(&c.kind)?;
        let old=sqlx::query("SELECT revision,kind FROM entities WHERE id=?").bind(&c.id).fetch_optional(&mut **tx).await?;
        let revision=old.as_ref().map(|r|r.get::<i64,_>("revision") as u64).unwrap_or(0);
        if expected.is_some_and(|r|r!=revision) { return Err(StoreError::LocalEditConflict); }
        if old.as_ref().is_some_and(|r|r.get::<String,_>("kind")!=kind) { return Err(StoreError::InvalidPayload); }
        let heads=sqlx::query("SELECT clock,deleted,payload FROM entity_versions WHERE entity_id=?").bind(&c.id).fetch_all(&mut **tx).await?;
        // Ordinary edits/imports are not an explicit conflict-resolution intent.
        let differing=heads.first().is_some_and(|first|heads.iter().any(|head|head.get::<bool,_>("deleted")!=first.get::<bool,_>("deleted") || head.get::<Option<String>,_>("payload")!=first.get::<Option<String>,_>("payload")));
        if differing && !resolve { return Err(StoreError::LocalEditConflict); }
        let payload=c.payload.as_ref().map(serde_json::to_string).transpose()?;
        if !differing && !heads.is_empty() && heads[0].get::<bool,_>("deleted")==c.deleted && heads[0].get::<Option<String>,_>("payload")==payload { return Ok(false); }
        let mut clock=BTreeMap::<String,u64>::new();
        for head in heads { let previous:BTreeMap<String,u64>=serde_json::from_str(&head.get::<String,_>("clock"))?; for (id,n) in previous { let x=clock.entry(id).or_default(); *x=(*x).max(n); } }
        let meta=sqlx::query("SELECT device_id,sequence,revision FROM metadata WHERE singleton=1").fetch_one(&mut **tx).await?;
        let device:String=meta.get("device_id");
        let mut seq=(meta.get::<i64,_>("sequence") as u64).max(clock.get(&device).copied().unwrap_or(0));
        let workspace_revision=meta.get::<i64,_>("revision") as u64;
        if seq>=MAX_SAFE || revision>=MAX_SAFE || workspace_revision>=MAX_SAFE { return Err(StoreError::SequenceExhausted); }
        seq+=1; clock.insert(device.clone(),seq);
        sqlx::query("INSERT INTO entities(id,kind,revision) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision")
            .bind(&c.id).bind(kind).bind((revision+1) as i64).execute(&mut **tx).await?;
        sqlx::query("DELETE FROM entity_versions WHERE entity_id=?").bind(&c.id).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO entity_versions(version_id,entity_id,clock,deleted,payload) VALUES(?,?,?,?,?)")
            .bind(format!("{device}:{seq}")).bind(&c.id).bind(serde_json::to_string(&clock)?).bind(c.deleted).bind(payload).execute(&mut **tx).await?;
        replication::seed_fingerprints(tx).await?;
        sqlx::query("UPDATE metadata SET sequence=?,revision=revision+1,dirty=1 WHERE singleton=1").bind(seq as i64).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO outbox(kind,entity_id,workspace_revision) VALUES('rebuild_reminders',?,?)").bind(&c.id).bind((workspace_revision+1) as i64).execute(&mut **tx).await?;
        Ok(true)
    }
    pub async fn preview_import(&self,draft:ImportDraft)->Result<ImportPreview> {
        if draft.workspace_id!=self.workspace_id { return Err(StoreError::WorkspaceMismatch); }
        if draft.generation.is_empty()||draft.fingerprint.is_empty() { return Err(StoreError::InvalidPayload); }
        let mut ids=std::collections::BTreeSet::new();
        for c in &draft.commands { validation::validate(c)?; if !ids.insert(&c.id) { return Err(StoreError::InvalidPayload); } }
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let workspace=self.read(&mut tx).await?;
        let encoded=serde_json::to_string(&draft.commands)?;
        let hash=format!("{:x}",Sha256::digest(serde_json::to_vec(&draft)?));
        let mut added=0; let mut updated=0; let mut deleted=0;
        for c in &draft.commands {
            let existing=workspace.entities.iter().find(|e|e.id==c.id);
            if existing.is_some_and(|e|e.kind!=c.kind) { return Err(StoreError::InvalidPayload); }
            if existing.is_some_and(|e|e.versions.len()!=1) { return Err(StoreError::ImportConflict); }
            if existing.is_some_and(|e|e.versions.len()==1&&e.versions[0].payload==c.payload&&e.versions[0].deleted==c.deleted) { continue; }
            if c.deleted {deleted+=1;} else if existing.is_some(){updated+=1;} else {added+=1;}
        }
        validation::validate_transaction(&workspace,&draft.commands)?;
        let preview=ImportPreview {preview_id:Uuid::new_v4().to_string(),workspace_id:self.workspace_id.clone(),workspace_revision:workspace.workspace_revision,input_hash:hash,generation:draft.generation,fingerprint:draft.fingerprint,added,updated,deleted};
        sqlx::query("INSERT INTO import_selection(singleton,generation,fingerprint) VALUES(1,?,?) ON CONFLICT(singleton) DO UPDATE SET generation=excluded.generation,fingerprint=excluded.fingerprint")
            .bind(&preview.generation).bind(&preview.fingerprint).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO import_previews(id,revision,generation,fingerprint,input_hash,commands) VALUES(?,?,?,?,?,?)")
            .bind(&preview.preview_id).bind(preview.workspace_revision as i64).bind(&preview.generation).bind(&preview.fingerprint).bind(&preview.input_hash).bind(encoded).execute(&mut *tx).await?;
        tx.commit().await?; Ok(preview)
    }
    pub async fn apply_import(&self,preview_id:&str)->Result<Workspace> {
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let row=sqlx::query("SELECT p.commands FROM import_previews p JOIN metadata m ON m.singleton=1 JOIN import_selection s ON s.singleton=1 WHERE p.id=? AND p.consumed=0 AND p.revision=m.revision AND p.generation=s.generation AND p.fingerprint=s.fingerprint")
            .bind(preview_id).fetch_optional(&mut *tx).await?.ok_or(StoreError::PreviewStale)?;
        let commands:Vec<Command>=serde_json::from_str(&row.get::<String,_>("commands"))?;
        let workspace=self.read(&mut tx).await?;
        validation::validate_transaction(&workspace,&commands)?;
        for c in commands { Self::write(&mut tx,&c,None).await?; }
        sqlx::query("UPDATE import_previews SET consumed=1 WHERE id=?").bind(preview_id).execute(&mut *tx).await?;
        let workspace=self.read(&mut tx).await?; tx.commit().await?; Ok(workspace)
    }
    /// Revision-bound replacement of this database's business state, never its
    /// installation identity or other workspaces/files. Missing records are gone.
    pub async fn replace_preview(&self,snapshot:&crate::sync::snapshot::SyncSnapshot,revision:u64)->Result<Workspace> {
        snapshot.validate()?;
        let _guard=self.gate.lock().await;
        let mut tx=self.pool.begin().await?;
        let meta=sqlx::query("SELECT revision,device_id FROM metadata WHERE singleton=1").fetch_one(&mut *tx).await?;
        if meta.get::<i64,_>("revision") as u64!=revision {return Err(StoreError::PreviewStale);}
        if revision>=MAX_SAFE {return Err(StoreError::SequenceExhausted);}
        let device:String=meta.get("device_id");
        // Keep entity revisions monotonic even when replacing the same ID.
        let revisions:BTreeMap<String,u64>=sqlx::query("SELECT id,revision FROM entities").fetch_all(&mut *tx).await?.into_iter().map(|r|(r.get("id"),r.get::<i64,_>("revision") as u64)).collect();
        Self::execute_schema(&mut tx,"DELETE FROM notification_receipts; DELETE FROM notification_events; DELETE FROM reminder_jobs; DELETE FROM source_mappings; DELETE FROM import_previews; DELETE FROM import_selection; DELETE FROM outbox; DELETE FROM pending_uploads; DELETE FROM remote_cache; DELETE FROM sync_header; DELETE FROM sync_failure; DELETE FROM legacy_event_versions; DELETE FROM version_fingerprints; DELETE FROM entity_versions; DELETE FROM entities;").await?;
        let mut observed=0;
        for entity in snapshot.entities() {
            let previous=revisions.get(entity.id.as_str()).copied().unwrap_or(0);
            if previous>=MAX_SAFE {return Err(StoreError::SequenceExhausted);}
            sqlx::query("INSERT INTO entities VALUES(?,?,?)").bind(&entity.id).bind(serde_json::to_string(&entity.kind)?).bind((previous+1) as i64).execute(&mut *tx).await?;
            for version in &entity.versions {
                observed=observed.max(version.clock.get(&device).copied().unwrap_or(0));
                sqlx::query("INSERT INTO entity_versions VALUES(?,?,?,?,?)").bind(&version.version_id).bind(&entity.id).bind(serde_json::to_string(&version.clock)?).bind(version.deleted).bind(version.payload.as_ref().map(serde_json::to_string).transpose()?).execute(&mut *tx).await?;
            }
        }
        replication::seed_fingerprints(&mut tx).await?;
        let conflicts=snapshot.entities().iter().filter(|e|crate::sync::merge::conflicted(&e.versions)).count();
        sqlx::query("UPDATE metadata SET revision=revision+1,sequence=MAX(sequence,?),dirty=1 WHERE singleton=1").bind(observed as i64).execute(&mut *tx).await?;
        // Imported sources must not start syncing against an unrelated local session.
        sqlx::query("UPDATE integration_settings SET cloud_enabled=0,xxt_enabled=0,generation=generation+1,target=NULL,status='\"off\"',pending_uploads=0,downloaded=0,conflicts=?,last_success_at=NULL WHERE singleton=1").bind(conflicts as i64).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO outbox(kind,workspace_revision) VALUES('rebuild_reminders',?)").bind((revision+1) as i64).execute(&mut *tx).await?;
        let workspace=self.read(&mut tx).await?;
        tx.commit().await?;
        Ok(workspace)
    }
    pub async fn list_notification_events(&self)->Result<Vec<crate::notifications::NotificationEvent>> {
        let rows=sqlx::query("SELECT e.id,e.entity_id,e.kind,e.payload,CASE WHEN r.event_id IS NULL THEN 0 ELSE 1 END AS read FROM notification_events e LEFT JOIN notification_receipts r ON r.event_id=e.id AND r.channel='message_center' ORDER BY e.id DESC")
            .fetch_all(&self.pool).await?;
        rows.into_iter().map(|row| Ok(crate::notifications::NotificationEvent{
            id:row.get("id"),entity_id:row.get("entity_id"),kind:row.get("kind"),payload:serde_json::from_str(&row.get::<String,_>("payload"))?,read:row.get::<i64,_>("read")!=0
        })).collect()
    }
    pub async fn mark_notification_read(&self,event_id:&str)->Result<()> {
        sqlx::query("INSERT OR IGNORE INTO notification_receipts(event_id,channel) VALUES(?, 'message_center')").bind(event_id).execute(&self.pool).await?;
        Ok(())
    }
}
