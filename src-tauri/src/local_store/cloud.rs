// SPDX-License-Identifier: AGPL-3.0-or-later
// 历史集成设置表定义：保留数据库迁移所需的授权、配置和包元数据结构。
// 仅提供本地 SQLite 建表语句；遗留 cloud 命名不表示实现了云端传输。

pub(super) const SCHEMA: &str = "
CREATE TABLE integration_settings (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 cloud_enabled INTEGER NOT NULL DEFAULT 0 CHECK(cloud_enabled IN(0,1)),
 xxt_enabled INTEGER NOT NULL DEFAULT 0 CHECK(xxt_enabled IN(0,1)),
 generation INTEGER NOT NULL DEFAULT 0,
 target TEXT,
 status TEXT NOT NULL DEFAULT '\"off\"',
 pending_uploads INTEGER NOT NULL DEFAULT 0,
 downloaded INTEGER NOT NULL DEFAULT 0,
 conflicts INTEGER NOT NULL DEFAULT 0,
 last_success_at TEXT
);
INSERT INTO integration_settings(singleton) VALUES(1);
";
