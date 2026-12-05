// SPDX-License-Identifier: AGPL-3.0-or-later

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
