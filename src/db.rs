use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::{CapturedClip, ClipItem, ClipRow};

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create data directory {}", parent.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                content TEXT,
                image_png BLOB,
                html BLOB,
                rtf BLOB,
                files_json TEXT,
                preview TEXT NOT NULL,
                hash TEXT NOT NULL UNIQUE,
                favorite INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                used_at INTEGER NOT NULL,
                use_count INTEGER NOT NULL DEFAULT 1
            );
            CREATE INDEX IF NOT EXISTS idx_entries_order
                ON entries(pinned DESC, used_at DESC, id DESC);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        Ok(Self { conn })
    }

    #[allow(dead_code)]
    pub fn capture(&self, clip: &CapturedClip) -> Result<i64> {
        self.capture_with_limit(clip, 5000)
    }

    pub fn capture_with_limit(&self, clip: &CapturedClip, limit: i64) -> Result<i64> {
        let now = unix_now();
        let files_json = if clip.files.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&clip.files)?)
        };
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM entries WHERE hash = ?1",
                params![clip.hash],
                |r| r.get(0),
            )
            .optional()?;

        let id = if let Some(id) = existing {
            self.conn.execute(
                "UPDATE entries SET content=?1, image_png=?2, html=?3, rtf=?4,
                 files_json=?5, preview=?6, used_at=?7, use_count=use_count+1 WHERE id=?8",
                params![
                    clip.content,
                    clip.image_png,
                    clip.html,
                    clip.rtf,
                    files_json,
                    clip.preview,
                    now,
                    id
                ],
            )?;
            id
        } else {
            self.conn.execute(
                "INSERT INTO entries
                 (kind, content, image_png, html, rtf, files_json, preview, hash,
                  created_at, used_at, use_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, 1)",
                params![
                    clip.kind,
                    clip.content,
                    clip.image_png,
                    clip.html,
                    clip.rtf,
                    files_json,
                    clip.preview,
                    clip.hash,
                    now
                ],
            )?;
            self.conn.last_insert_rowid()
        };

        // History is kept indefinitely for protected items. Only unprotected
        // records beyond the newest 5,000 are pruned.
        self.conn.execute(
            "DELETE FROM entries
             WHERE favorite = 0 AND pinned = 0 AND id NOT IN (
                 SELECT id FROM entries WHERE favorite = 0 AND pinned = 0
                 ORDER BY used_at DESC, id DESC LIMIT ?1
             )",
            params![limit.max(1)],
        )?;
        Ok(id)
    }

    pub fn list(&self, query: &str, filter: i64, limit: i64) -> Result<Vec<ClipRow>> {
        let pattern = format!("%{}%", escape_like(query.trim()));
        let (extra, _) = match filter {
            1 => (" AND favorite = 1", 0),
            2 => (" AND pinned = 1", 0),
            3 => (" AND kind IN ('text', 'link')", 0),
            4 => (" AND kind = 'image'", 0),
            5 => (" AND kind = 'files'", 0),
            _ => ("", 0),
        };
        let sql = format!(
            "SELECT id, kind, preview, favorite, pinned, created_at, used_at, use_count
             FROM entries
             WHERE preview LIKE ?1 ESCAPE '\\' COLLATE NOCASE {extra}
             ORDER BY pinned DESC, used_at DESC, id DESC LIMIT ?2"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![pattern, limit], map_row)
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())?;
        Ok(rows)
    }

    pub fn get(&self, id: i64) -> Result<Option<ClipItem>> {
        self.conn
            .query_row(
                "SELECT id, kind, content, image_png, html, rtf, files_json, preview, hash,
                        favorite, pinned, created_at, used_at, use_count
                 FROM entries WHERE id = ?1",
                params![id],
                |row| {
                    let files_json: Option<String> = row.get(6)?;
                    let files = files_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default();
                    Ok(ClipItem {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        content: row.get(2)?,
                        image_png: row.get(3)?,
                        html: row.get(4)?,
                        rtf: row.get(5)?,
                        files,
                        preview: row.get(7)?,
                        hash: row.get(8)?,
                        favorite: row.get::<_, i64>(9)? != 0,
                        pinned: row.get::<_, i64>(10)? != 0,
                        created_at: row.get(11)?,
                        used_at: row.get(12)?,
                        use_count: row.get(13)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn touch(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE entries SET used_at=?1, use_count=use_count+1 WHERE id=?2",
            params![unix_now(), id],
        )?;
        Ok(())
    }

    pub fn set_favorite(&self, id: i64, value: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE entries SET favorite=?1 WHERE id=?2",
            params![value as i64, id],
        )?;
        Ok(())
    }

    pub fn set_pinned(&self, id: i64, value: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE entries SET pinned=?1 WHERE id=?2",
            params![value as i64, id],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM entries WHERE id=?1", params![id])?;
        Ok(())
    }

    pub fn clear_unprotected(&self) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM entries WHERE pinned=0 AND favorite=0", [])?)
    }

    pub fn count(&self) -> Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .map_err(Into::into)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    #[allow(dead_code)]
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

fn map_row(row: &Row<'_>) -> rusqlite::Result<ClipRow> {
    Ok(ClipRow {
        id: row.get(0)?,
        kind: row.get(1)?,
        preview: row.get(2)?,
        favorite: row.get::<_, i64>(3)? != 0,
        pinned: row.get::<_, i64>(4)? != 0,
        created_at: row.get(5)?,
        used_at: row.get(6)?,
        use_count: row.get(7)?,
    })
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("FuckThePaste")
}

pub fn migrate_legacy_data_dir() -> Result<()> {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Ok(());
    };
    let legacy = local_app_data.join("PasteFlow");
    let current = local_app_data.join("FuckThePaste");
    if current.exists() || !legacy.exists() {
        return Ok(());
    }
    if fs::rename(&legacy, &current).is_ok() {
        return Ok(());
    }
    copy_directory(&legacy, &current)?;
    Ok(())
}

fn copy_directory(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{escape_like, Database};
    use crate::models::CapturedClip;

    #[test]
    fn escapes_like_wildcards() {
        assert_eq!(escape_like("100%_ok\\"), "100\\%\\_ok\\\\");
    }

    #[test]
    fn upsert_preserves_flags_and_orders_pins_first() {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let a = db
            .capture(&CapturedClip::text("alpha".into(), None, None))
            .unwrap();
        let b = db
            .capture(&CapturedClip::text("beta 100%".into(), None, None))
            .unwrap();
        db.set_pinned(a, true).unwrap();
        db.set_favorite(a, true).unwrap();
        db.capture(&CapturedClip::text("alpha".into(), None, None))
            .unwrap();
        let rows = db.list("", 0, 100).unwrap();
        assert_eq!(rows[0].id, a);
        assert!(rows[0].pinned && rows[0].favorite);
        assert_eq!(db.list("%", 0, 100).unwrap()[0].id, b);
        assert_eq!(db.get(a).unwrap().unwrap().use_count, 2);
    }
}
