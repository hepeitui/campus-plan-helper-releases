// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local-only notification records and honest platform capability reporting.
use serde::Serialize;
use crate::local_store::{LocalStore, Result as StoreResult};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEvent {
    pub id: String,
    pub entity_id: Option<String>,
    pub kind: String,
    pub payload: serde_json::Value,
    pub read: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NotificationStatus { Available, NotificationsUnavailable }

pub async fn list(store: &LocalStore) -> StoreResult<Vec<NotificationEvent>> { store.list_notification_events().await }
pub async fn mark_read(store: &LocalStore, event_id: &str) -> StoreResult<()> { store.mark_notification_read(event_id).await }
