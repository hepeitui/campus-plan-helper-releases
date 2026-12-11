// SPDX-License-Identifier: AGPL-3.0-or-later
// 保存因果版本指纹，将历史事件迁移为任务并保留旧版本及墓碑。
use super::*;
pub(super) const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS version_fingerprints(version_id TEXT PRIMARY KEY,entity_id TEXT NOT NULL,kind TEXT NOT NULL,clock TEXT NOT NULL,deleted INTEGER NOT NULL,payload_hash TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS legacy_event_versions(version_id TEXT PRIMARY KEY,entity_id TEXT NOT NULL,clock TEXT NOT NULL,deleted INTEGER NOT NULL,payload TEXT);
";
// 登记或核验版本指纹，拒绝同一版本 ID 内容不符或同一实体的时钟重复。
async fn fingerprint(tx:&mut Transaction<'_,Sqlite>,id:&str,kind:&str,v:&Version)->Result<()> {
    let clock=serde_json::to_string(&v.clock)?;
    let hash=format!("{:x}",Sha256::digest(serde_json::to_vec(&v.payload)?));
    if let Some(row)=sqlx::query("SELECT * FROM version_fingerprints WHERE version_id=?").bind(&v.version_id).fetch_optional(&mut **tx).await? {
        if row.get::<String,_>("entity_id")!=id || row.get::<String,_>("kind")!=kind || row.get::<String,_>("clock")!=clock || row.get::<bool,_>("deleted")!=v.deleted || row.get::<String,_>("payload_hash")!=hash {return Err(StoreError::ProtocolCorruption);}
    } else {
        // 即使已清理旧版本，时钟相同而版本 ID 不同也表示数据损坏。
        let rows=sqlx::query("SELECT clock FROM version_fingerprints WHERE entity_id=?").bind(id).fetch_all(&mut **tx).await?;
        for row in rows {let previous:BTreeMap<String,u64>=serde_json::from_str(&row.get::<String,_>("clock"))?; if previous.iter().all(|(d,n)|*n==v.clock.get(d).copied().unwrap_or(0)) && v.clock.iter().all(|(d,n)|*n==previous.get(d).copied().unwrap_or(0)) {return Err(StoreError::ProtocolCorruption);}}
        sqlx::query("INSERT INTO version_fingerprints VALUES(?,?,?,?,?,?)").bind(&v.version_id).bind(id).bind(kind).bind(clock).bind(v.deleted).bind(hash).execute(&mut **tx).await?;
    }
    Ok(())
}
// 为已入库但尚未登记指纹的实体版本补建指纹。
pub(super) async fn seed_fingerprints(tx:&mut Transaction<'_,Sqlite>)->Result<()> {
    let rows=sqlx::query("SELECT v.*,e.kind FROM entity_versions v JOIN entities e ON e.id=v.entity_id LEFT JOIN version_fingerprints f ON f.version_id=v.version_id WHERE f.version_id IS NULL").fetch_all(&mut **tx).await?;
    for r in rows {let payload:Option<String>=r.get("payload"); let v=Version{version_id:r.get("version_id"),clock:serde_json::from_str(&r.get::<String,_>("clock"))?,deleted:r.get("deleted"),payload:payload.map(|s|serde_json::from_str(&s)).transpose()?}; fingerprint(tx,&r.get::<String,_>("entity_id"),&r.get::<String,_>("kind"),&v).await?;}
    Ok(())
}

// 将历史事件迁移成任务，保留旧版本供迁移追溯并安排重建提醒。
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
        sqlx::query("UPDATE metadata SET revision=revision+1 WHERE singleton=1").execute(&mut **tx).await?;
    }
    Ok(())
}
