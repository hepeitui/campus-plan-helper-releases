// SPDX-License-Identifier: AGPL-3.0-or-later
// 本地通知查询与已读操作：将存储中的通知记录映射为前端可序列化结果。
// 单独表达系统通知可用性；记录存在不代表系统横幅已展示。
//! 通知记录仅存本地，平台能力按实际情况报告。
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

// 列出本地存储中的通知事件，供界面展示。
pub async fn list(store: &LocalStore) -> StoreResult<Vec<NotificationEvent>> { store.list_notification_events().await }
// 将指定事件标记为已读，使之后查询能拿到更新后的状态。
pub async fn mark_read(store: &LocalStore, event_id: &str) -> StoreResult<()> { store.mark_notification_read(event_id).await }
