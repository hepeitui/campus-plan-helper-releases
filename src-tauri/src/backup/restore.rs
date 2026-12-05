// SPDX-License-Identifier: AGPL-3.0-or-later
use super::format::TransferBody;
use crate::{local_store::LocalStore,model::Workspace};
type Result<T,E=String> = std::result::Result<T,E>;

/// File replacement never imports learning records or touches login storage.
pub async fn apply(store:&LocalStore,body:TransferBody,revision:u64)->Result<Workspace> {
    if body.format!=1 {return Err("TRANSFER_FORMAT_INVALID".into());}
    body.snapshot.validate().map_err(|_|"TRANSFER_FORMAT_INVALID")?;
    let local=store.load_workspace(store.workspace_id()).await.map_err(|e|e.to_string())?;
    let local=crate::sync::snapshot::SyncSnapshot::from_workspace(&local).map_err(|e|e.to_string())?;
    let snapshot=body.snapshot.without_xxt_related_to(&local);
    store.replace_preview(&snapshot,revision).await.map_err(|e|e.to_string())
}
