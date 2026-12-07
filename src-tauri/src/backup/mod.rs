// SPDX-License-Identifier: AGPL-3.0-or-later
// 记录包模块入口：集中声明格式处理和恢复事务两个职责边界。
// 编解码由 format 提供，覆盖当前工作区的应用流程由 restore 执行。
pub mod format;
pub mod restore;
