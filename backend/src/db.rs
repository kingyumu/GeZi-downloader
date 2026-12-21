// GeZi for fnOS —— SQLite 持久化（账号 / 任务 / 历史 / 设置）
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::error::{AppError, AppResult};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub struct Db {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRow {
    pub id: String,
    pub pan: String,
    pub name: String,
    pub avatar: String,
    /// 已加密的凭证 JSON
    #[serde(skip_serializing)]
    pub credential: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRow {
    pub id: String,
    pub pan: String,
    pub name: String,
    pub size: i64,
    pub path: String,
    pub finished_at: i64,
}

impl Db {
    /// 供同 crate 的任务表扩展使用
    pub(crate) fn conn(&self) -> parking_lot::MutexGuard<'_, Connection> {
        self.conn.lock()
    }

    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS accounts (
                id TEXT PRIMARY KEY,
                uid INTEGER NOT NULL,
                pan TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                avatar TEXT NOT NULL DEFAULT '',
                credential TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_accounts_uid ON accounts(uid, pan);

            CREATE TABLE IF NOT EXISTS history (
                id TEXT PRIMARY KEY,
                uid INTEGER NOT NULL,
                pan TEXT NOT NULL,
                name TEXT NOT NULL,
                size INTEGER NOT NULL,
                path TEXT NOT NULL,
                finished_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_uid ON history(uid, finished_at DESC);

            CREATE TABLE IF NOT EXISTS settings (
                uid INTEGER PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS favorites (
                id TEXT PRIMARY KEY,
                uid INTEGER NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_favorites_uid ON favorites(uid, created_at DESC);

            CREATE TABLE IF NOT EXISTS shares (
                key TEXT PRIMARY KEY,
                uid INTEGER NOT NULL,
                json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tasks (
                id TEXT PRIMARY KEY,
                uid INTEGER NOT NULL,
                pan TEXT NOT NULL,
                name TEXT NOT NULL,
                dest_dir TEXT NOT NULL,
                spec TEXT NOT NULL,
                status TEXT NOT NULL,
                total INTEGER NOT NULL DEFAULT 0,
                done INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_tasks_uid ON tasks(uid, created_at DESC);
            "#,
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    // ---------- 账号 ----------
    pub fn list_accounts(&self, uid: i64) -> AppResult<Vec<AccountRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, pan, name, avatar, credential, created_at, updated_at FROM accounts WHERE uid = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map(params![uid], |r| {
                Ok(AccountRow {
                    id: r.get(0)?,
                    pan: r.get(1)?,
                    name: r.get(2)?,
                    avatar: r.get(3)?,
                    credential: r.get(4)?,
                    created_at: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_account(&self, uid: i64, id: &str) -> AppResult<Option<AccountRow>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT id, pan, name, avatar, credential, created_at, updated_at FROM accounts WHERE uid = ?1 AND id = ?2",
                params![uid, id],
                |r| {
                    Ok(AccountRow {
                        id: r.get(0)?,
                        pan: r.get(1)?,
                        name: r.get(2)?,
                        avatar: r.get(3)?,
                        credential: r.get(4)?,
                        created_at: r.get(5)?,
                        updated_at: r.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_account(&self, uid: i64, acc: &AccountRow) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            r#"INSERT INTO accounts (id, uid, pan, name, avatar, credential, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
               ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name, avatar = excluded.avatar,
                 credential = excluded.credential, updated_at = excluded.updated_at"#,
            params![
                acc.id,
                uid,
                acc.pan,
                acc.name,
                acc.avatar,
                acc.credential,
                acc.created_at,
                acc.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn delete_account(&self, uid: i64, id: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM accounts WHERE uid = ?1 AND id = ?2",
            params![uid, id],
        )?;
        Ok(())
    }

    // ---------- 设置 ----------
    pub fn get_settings(&self, uid: i64) -> AppResult<Option<String>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row("SELECT json FROM settings WHERE uid = ?1", params![uid], |r| {
                r.get::<_, String>(0)
            })
            .optional()?;
        Ok(row)
    }

    pub fn save_settings(&self, uid: i64, json: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO settings (uid, json) VALUES (?1, ?2)
             ON CONFLICT(uid) DO UPDATE SET json = excluded.json",
            params![uid, json],
        )?;
        Ok(())
    }

    // ---------- 历史 ----------
    pub fn add_history(&self, uid: i64, h: &HistoryRow) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO history (id, uid, pan, name, size, path, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![h.id, uid, h.pan, h.name, h.size, h.path, h.finished_at],
        )?;
        Ok(())
    }

    pub fn list_history(&self, uid: i64, limit: i64) -> AppResult<Vec<HistoryRow>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, pan, name, size, path, finished_at FROM history
             WHERE uid = ?1 ORDER BY finished_at DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![uid, limit], |r| {
                Ok(HistoryRow {
                    id: r.get(0)?,
                    pan: r.get(1)?,
                    name: r.get(2)?,
                    size: r.get(3)?,
                    path: r.get(4)?,
                    finished_at: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_history(&self, uid: i64) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM history WHERE uid = ?1", params![uid])?;
        Ok(())
    }

    pub fn delete_history(&self, uid: i64, id: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM history WHERE uid = ?1 AND id = ?2",
            params![uid, id],
        )?;
        Ok(())
    }

    pub fn pool_err(e: rusqlite::Error) -> AppError {
        AppError::Internal(format!("数据库错误: {e}"))
    }
}
