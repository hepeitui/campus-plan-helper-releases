// SPDX-License-Identifier: AGPL-3.0-or-later
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind { Semester, Course, CourseException, Event, Task, Schedule, Observance, Project, SourceBinding }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Version {
    pub version_id: String,
    pub clock: BTreeMap<String, u64>,
    pub deleted: bool,
    pub payload: Option<Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entity { pub id: String, pub kind: EntityKind, pub revision: u64, pub versions: Vec<Version> }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings { pub cloud_enabled: bool, pub xxt_enabled: bool }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub workspace_id: String, pub workspace_revision: u64, pub device_id: String,
    pub entities: Vec<Entity>, pub settings: Settings,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Command { pub id: String, pub kind: EntityKind, pub deleted: bool, pub payload: Option<Value> }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportDraft {
    pub workspace_id: String,
    /// Changes whenever the user selects another input or connection target.
    pub generation: String,
    pub fingerprint: String,
    pub commands: Vec<Command>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub preview_id: String, pub workspace_id: String, pub workspace_revision: u64,
    pub input_hash: String, pub generation: String, pub fingerprint: String,
    pub added: usize, pub updated: usize, pub deleted: usize,
}
