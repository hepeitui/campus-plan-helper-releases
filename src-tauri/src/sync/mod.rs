// SPDX-License-Identifier: AGPL-3.0-or-later
// 快照与因果版本模块入口：组织格式契约、快照规范化及版本合并实现。
// 这些能力用于本地记录迁移与历史格式处理，本模块本身不执行云端通信。
pub mod remote_store;
pub mod snapshot;
pub mod merge;
