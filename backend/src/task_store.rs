// GeZi for fnOS —— 任务持久化（重启后可恢复）
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::error::AppResult;
use crate::engine::now;
use crate::db::Db;
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone)]
pub struct TaskRow {
    pub id: String,
    pub uid: i64,
    pub pan: String,
    pub name: String,
    pub dest_dir: String,
    pub spec: String,
    pub status: String,
    pub total: i64,
    pub done: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Db {
    pub fn upsert_task(&self, row: &TaskRow) -> AppResult<()> {
        let conn = self.conn();
        conn.execute(
            r#"INSERT INTO tasks (id, uid, pan, name, dest_dir, spec, status, total, done, created_at, updated_at)
               VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
               ON CONFLICT(id) DO UPDATE SET
                 status=excluded.status, total=excluded.total, done=excluded.done,
                 spec=excluded.spec, updated_at=excluded.updated_at"#,
            params![
                row.id,
                row.uid,
                row.pan,
                row.name,
                row.dest_dir,
                row.spec,
                row.status,
                row.total,
                row.done,
                row.created_at,
                row.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn update_task_progress(&self, id: &str, status: &str, total: i64, done: i64) -> AppResult<()> {
        let conn = self.conn();
        conn.execute(
            "UPDATE tasks SET status=?2, total=?3, done=?4, updated_at=?5 WHERE id=?1",
            params![id, status, total, done, now()],
        )?;
        Ok(())
    }

    pub fn delete_task_row(&self, id: &str) -> AppResult<()> {
        let conn = self.conn();
        conn.execute("DELETE FROM tasks WHERE id=?1", params![id])?;
        Ok(())
    }

    /// 启动时可恢复的任务（非终态）
    pub fn list_restorable_tasks(&self) -> AppResult<Vec<TaskRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, uid, pan, name, dest_dir, spec, status, total, done, created_at, updated_at
             FROM tasks WHERE status NOT IN ('done','canceled') ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TaskRow {
                    id: r.get(0)?,
                    uid: r.get(1)?,
                    pan: r.get(2)?,
                    name: r.get(3)?,
                    dest_dir: r.get(4)?,
                    spec: r.get(5)?,
                    status: r.get(6)?,
                    total: r.get(7)?,
                    done: r.get(8)?,
                    created_at: r.get(9)?,
                    updated_at: r.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

impl Db {
    pub fn save_share(&self, key: &str, uid: i64, json: &str) -> AppResult<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT OR REPLACE INTO shares (key, uid, json, created_at) VALUES (?1,?2,?3,?4)",
            params![key, uid, json, now()],
        )?;
        Ok(())
    }

    pub fn load_share(&self, key: &str, uid: i64) -> AppResult<Option<String>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT json FROM shares WHERE key=?1 AND uid=?2",
                params![key, uid],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(row)
    }

    pub fn prune_shares(&self, older_than_secs: i64) -> AppResult<()> {
        let conn = self.conn();
        conn.execute(
            "DELETE FROM shares WHERE created_at < ?1",
            params![now() - older_than_secs],
        )?;
        Ok(())
    }
}
