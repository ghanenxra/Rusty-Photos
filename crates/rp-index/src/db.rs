//! SQLite WAL database wrapper for cached devices, albums, and media items.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use rp_core::{
    Album, DeviceId, DeviceInfo, DeviceKind, MediaFilter, MediaItem, MediaKind, MediaSummary,
    RemoteId, SortOrder, ThumbState,
};
use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;

/// Errors raised by SQLite index operations.
#[derive(Debug, Error)]
pub enum IndexError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("index lock poisoned")]
    LockPoisoned,

    #[error("transport error: {0}")]
    Transport(#[from] rp_core::TransportError),
}

/// Summary of a previously indexed device for offline startup.
#[derive(Debug, Clone)]
pub struct CachedDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub last_seen: i64,
}

/// Lightweight fingerprint row used to compute incremental reconnect diffs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingRow {
    pub id: i64,
    pub remote_id: String,
    pub size: u64,
    pub modified_at: i64,
}

/// Thread-safe handle to the SQLite WAL index database.
#[derive(Debug, Clone)]
pub struct IndexDb {
    conn: Arc<Mutex<Connection>>,
}

impl IndexDb {
    /// Open or create the index database at `path`, enabling WAL mode and applying schema DDL.
    pub fn open(path: &Path) -> Result<Self, IndexError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        configure_and_migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Open an in-memory database (used by unit tests).
    pub fn open_in_memory() -> Result<Self, IndexError> {
        let conn = Connection::open_in_memory()?;
        configure_and_migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, IndexError> {
        self.conn.lock().map_err(|_| IndexError::LockPoisoned)
    }

    /// Record or update a device row when connected.
    pub fn upsert_device(&self, info: &DeviceInfo, now_ts: i64) -> Result<(), IndexError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO devices (id, name, kind, last_seen)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               kind = excluded.kind,
               last_seen = excluded.last_seen",
            params![info.id.0, info.name, info.kind.as_str(), now_ts],
        )?;
        Ok(())
    }

    /// Update only `last_seen` for a known device (called on disconnect to start offline timeout).
    pub fn touch_device_last_seen(&self, device_id: &str, now_ts: i64) -> Result<(), IndexError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE devices SET last_seen = ?1 WHERE id = ?2",
            params![now_ts, device_id],
        )?;
        Ok(())
    }

    /// List previously seen devices ordered by most recently connected first.
    pub fn list_devices(&self) -> Result<Vec<CachedDevice>, IndexError> {
        let conn = self.lock()?;
        let mut stmt =
            conn.prepare("SELECT id, name, kind, last_seen FROM devices ORDER BY last_seen DESC")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CachedDevice {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: DeviceKind::parse(&row.get::<_, String>(2)?),
                    last_seen: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Load path -> fingerprint map for incremental reconnect diffing.
    pub fn load_existing_fingerprints(
        &self,
        device_id: &str,
    ) -> Result<HashMap<String, ExistingRow>, IndexError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT path, id, remote_id, size, modified_at FROM media WHERE device_id = ?1",
        )?;
        let mut map = HashMap::new();
        let rows = stmt.query_map(params![device_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                ExistingRow {
                    id: row.get(1)?,
                    remote_id: row.get(2)?,
                    size: row.get::<_, i64>(3)?.max(0) as u64,
                    modified_at: row.get(4)?,
                },
            ))
        })?;
        for row in rows {
            let (path, existing) = row?;
            map.insert(path, existing);
        }
        Ok(map)
    }

    /// Insert or update a batch of media rows inside a single transaction (WAL unplug-safe).
    pub fn upsert_media_batch(
        &self,
        device_id: &str,
        batch: &[MediaUpsert],
    ) -> Result<(), IndexError> {
        if batch.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut album_cache: HashMap<String, i64> = HashMap::new();

        for item in batch {
            let album_id = if let Some(&cached) = album_cache.get(&item.album_path) {
                cached
            } else {
                tx.execute(
                    "INSERT INTO albums (device_id, name, path, item_count)
                     VALUES (?1, ?2, ?3, 0)
                     ON CONFLICT(device_id, path) DO UPDATE SET name = excluded.name",
                    params![device_id, item.album_name, item.album_path],
                )?;
                let id: i64 = tx.query_row(
                    "SELECT id FROM albums WHERE device_id = ?1 AND path = ?2",
                    params![device_id, item.album_path],
                    |r| r.get(0),
                )?;
                album_cache.insert(item.album_path.clone(), id);
                id
            };

            tx.execute(
                "INSERT INTO media (
                    device_id, remote_id, path, filename, kind, size,
                    taken_at, modified_at, width, height, duration_ms,
                    album_id, hash, thumb_state, is_favorite
                 )
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(device_id, path) DO UPDATE SET
                    remote_id = excluded.remote_id,
                    filename = excluded.filename,
                    kind = excluded.kind,
                    size = excluded.size,
                    taken_at = COALESCE(excluded.taken_at, media.taken_at),
                    modified_at = excluded.modified_at,
                    width = COALESCE(excluded.width, media.width),
                    height = COALESCE(excluded.height, media.height),
                    duration_ms = COALESCE(excluded.duration_ms, media.duration_ms),
                    album_id = excluded.album_id,
                    hash = excluded.hash,
                    thumb_state = CASE
                        WHEN media.hash = excluded.hash THEN media.thumb_state
                        ELSE 0
                    END,
                    is_favorite = excluded.is_favorite",
                params![
                    device_id,
                    item.remote_id,
                    item.path,
                    item.filename,
                    item.kind.as_str(),
                    item.size as i64,
                    item.taken_at,
                    item.modified_at,
                    item.width.map(i64::from),
                    item.height.map(i64::from),
                    item.duration_ms.map(i64::from),
                    album_id,
                    item.hash,
                    item.thumb_state as i64,
                    i64::from(item.is_favorite),
                ],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Delete media rows by ID (called only after a full scan completes cleanly).
    pub fn delete_media_ids(&self, ids: &[i64]) -> Result<(), IndexError> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("DELETE FROM media WHERE id = ?1")?;
            for id in ids {
                stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Recompute album item counts, cover media IDs, and remove empty albums.
    pub fn refresh_albums(&self, device_id: &str) -> Result<u64, IndexError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM albums
             WHERE device_id = ?1
               AND NOT EXISTS (SELECT 1 FROM media m WHERE m.album_id = albums.id)",
            params![device_id],
        )?;
        tx.execute(
            "UPDATE albums SET
                item_count = (
                    SELECT COUNT(*) FROM media m
                    WHERE m.album_id = albums.id AND m.deleted_at IS NULL
                ),
                cover_media_id = (
                    SELECT m.id FROM media m
                    WHERE m.album_id = albums.id AND m.deleted_at IS NULL
                    ORDER BY COALESCE(m.taken_at, m.modified_at) DESC, m.id DESC
                    LIMIT 1
                )
             WHERE device_id = ?1",
            params![device_id],
        )?;
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM albums WHERE device_id = ?1",
            params![device_id],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(count.max(0) as u64)
    }

    /// Move items softly into the Recycle Bin (leaves phone files untouched).
    pub fn move_to_recycle_bin(&self, ids: &[i64], deleted_at: i64) -> Result<usize, IndexError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut changed = 0usize;
        {
            let mut stmt = tx
                .prepare("UPDATE media SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")?;
            for id in ids {
                changed += stmt.execute(params![deleted_at, id])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Restore items from the Recycle Bin back into active gallery views.
    pub fn restore_from_recycle_bin(&self, ids: &[i64]) -> Result<usize, IndexError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut changed = 0usize;
        {
            let mut stmt = tx.prepare("UPDATE media SET deleted_at = NULL WHERE id = ?1")?;
            for id in ids {
                changed += stmt.execute(params![id])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Count items currently sitting inside a device's Recycle Bin.
    pub fn count_recycle_bin(&self, device_id: &str) -> Result<u64, IndexError> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM media WHERE device_id = ?1 AND deleted_at IS NOT NULL",
            params![device_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    /// Update a media item's thumbnail status after disk cache write/failure.
    pub fn set_thumb_state(&self, media_id: i64, state: ThumbState) -> Result<(), IndexError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE media SET thumb_state = ?1 WHERE id = ?2",
            params![state as i64, media_id],
        )?;
        Ok(())
    }

    /// Backfill EXIF/video metadata discovered during thumbnail generation.
    pub fn update_media_metadata(
        &self,
        media_id: i64,
        taken_at: Option<i64>,
        width: Option<u32>,
        height: Option<u32>,
        duration_ms: Option<u32>,
    ) -> Result<(), IndexError> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE media SET
                taken_at = COALESCE(?1, taken_at),
                width = COALESCE(?2, width),
                height = COALESCE(?3, height),
                duration_ms = COALESCE(?4, duration_ms)
             WHERE id = ?5",
            params![
                taken_at,
                width.map(i64::from),
                height.map(i64::from),
                duration_ms.map(i64::from),
                media_id,
            ],
        )?;
        Ok(())
    }

    /// Query compact gallery summaries matching `filter` and `sort`.
    pub fn query_summaries(
        &self,
        device_id: &str,
        filter: &MediaFilter,
        sort: SortOrder,
    ) -> Result<Vec<MediaSummary>, IndexError> {
        let conn = self.lock()?;
        let order = match sort {
            SortOrder::NewestFirst => "DESC",
            SortOrder::OldestFirst => "ASC",
        };
        let deleted_clause = if filter.only_deleted {
            "m.deleted_at IS NOT NULL"
        } else {
            "m.deleted_at IS NULL"
        };
        let mut exclude_clause = String::new();
        if !filter.only_deleted && !filter.excluded_album_paths.is_empty() {
            let placeholders: Vec<String> = (0..filter.excluded_album_paths.len())
                .map(|i| format!("?{}", 9 + i))
                .collect();
            exclude_clause = format!(
                " AND COALESCE(a.path, '') NOT IN ({})",
                placeholders.join(", ")
            );
        }
        let sql = format!(
            "SELECT m.id, COALESCE(m.album_id, 0), COALESCE(m.taken_at, m.modified_at) AS eff_ts,
                    m.size, COALESCE(m.width, 0), COALESCE(m.height, 0), COALESCE(m.duration_ms, 0),
                    m.kind, m.thumb_state, m.is_favorite, m.hash, m.filename, m.remote_id, m.path
             FROM media m
             LEFT JOIN albums a ON a.id = m.album_id
             WHERE m.device_id = ?1
               AND {deleted_clause}
               AND (?2 IS NULL OR m.kind = ?2)
               AND (?3 IS NULL OR m.album_id = ?3)
               AND (?4 = 0 OR m.is_favorite = 1)
               AND (?5 IS NULL OR COALESCE(m.taken_at, m.modified_at) >= ?5)
               AND (?6 IS NULL OR COALESCE(m.taken_at, m.modified_at) <= ?6)
               AND (?7 = '' OR m.filename LIKE ?8 OR COALESCE(a.name, '') LIKE ?8)
               {exclude_clause}
             ORDER BY eff_ts {order}, m.id {order}"
        );

        let kind_param = filter.kind.map(MediaKind::as_str);
        let search_trimmed = filter.search.trim();
        let search_like = format!("%{search_trimmed}%");

        let mut bind_vals: Vec<rusqlite::types::Value> = vec![
            device_id.to_string().into(),
            kind_param.map(ToOwned::to_owned).into(),
            filter.album_id.into(),
            i64::from(filter.favorites_only).into(),
            filter.date_range.from_ts.into(),
            filter.date_range.to_ts.into(),
            search_trimmed.to_string().into(),
            search_like.into(),
        ];
        if !filter.only_deleted {
            for path in &filter.excluded_album_paths {
                bind_vals.push(path.clone().into());
            }
        }

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_vals), |row| {
                Ok(MediaSummary {
                    id: row.get(0)?,
                    album_id: row.get(1)?,
                    effective_ts: row.get(2)?,
                    size: row.get::<_, i64>(3)?.max(0) as u64,
                    width: row.get::<_, i64>(4)?.max(0) as u32,
                    height: row.get::<_, i64>(5)?.max(0) as u32,
                    duration_ms: row.get::<_, i64>(6)?.max(0) as u32,
                    kind: MediaKind::parse(&row.get::<_, String>(7)?),
                    thumb_state: ThumbState::from_i64(row.get(8)?),
                    is_favorite: row.get::<_, i64>(9)? != 0,
                    hash: Arc::from(row.get::<_, String>(10)?),
                    filename: Arc::from(row.get::<_, String>(11)?),
                    remote_id: Arc::from(row.get::<_, String>(12)?),
                    path: Arc::from(row.get::<_, String>(13)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Load all active (non-deleted) media rows paired with their album name for per-folder backups.
    pub fn list_active_with_album(
        &self,
        device_id: &str,
    ) -> Result<Vec<(MediaSummary, String)>, IndexError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT m.id, COALESCE(m.album_id, 0), COALESCE(m.taken_at, m.modified_at) AS eff_ts,
                    m.size, COALESCE(m.width, 0), COALESCE(m.height, 0), COALESCE(m.duration_ms, 0),
                    m.kind, m.thumb_state, m.is_favorite, m.hash, m.filename, m.remote_id, m.path,
                    COALESCE(a.name, 'Other'), COALESCE(a.path, '')
             FROM media m
             LEFT JOIN albums a ON a.id = m.album_id
             WHERE m.device_id = ?1 AND m.deleted_at IS NULL
             ORDER BY COALESCE(a.path, '') ASC, eff_ts DESC",
        )?;
        let raw = stmt
            .query_map(params![device_id], |row| {
                let summary = MediaSummary {
                    id: row.get(0)?,
                    album_id: row.get(1)?,
                    effective_ts: row.get(2)?,
                    size: row.get::<_, i64>(3)?.max(0) as u64,
                    width: row.get::<_, i64>(4)?.max(0) as u32,
                    height: row.get::<_, i64>(5)?.max(0) as u32,
                    duration_ms: row.get::<_, i64>(6)?.max(0) as u32,
                    kind: MediaKind::parse(&row.get::<_, String>(7)?),
                    thumb_state: ThumbState::from_i64(row.get(8)?),
                    is_favorite: row.get::<_, i64>(9)? != 0,
                    hash: Arc::from(row.get::<_, String>(10)?),
                    filename: Arc::from(row.get::<_, String>(11)?),
                    remote_id: Arc::from(row.get::<_, String>(12)?),
                    path: Arc::from(row.get::<_, String>(13)?),
                };
                let name: String = row.get(14)?;
                let path: String = row.get(15)?;
                Ok((summary, name, path))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // Disambiguate duplicate leaf folder names (e.g. WhatsApp Images / Sent vs Telegram / Sent)
        let mut unique_names: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        for (_, name, path) in &raw {
            unique_names
                .entry(name.clone())
                .or_default()
                .insert(path.clone());
        }
        let out = raw
            .into_iter()
            .map(|(summary, name, path)| {
                let folder = if unique_names.get(&name).is_some_and(|paths| paths.len() > 1) {
                    let parent = path
                        .rsplit_once('/')
                        .and_then(|(p, _)| p.rsplit('/').next())
                        .filter(|s| !s.is_empty());
                    match parent {
                        Some(p) => format!("{p} - {name}"),
                        None => name,
                    }
                } else {
                    name
                };
                (summary, folder)
            })
            .collect();
        Ok(out)
    }

    /// Load albums with cover hashes and counts for a device.
    pub fn list_albums(&self, device_id: &str) -> Result<Vec<Album>, IndexError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT a.id, a.device_id, a.name, a.path, a.cover_media_id, m.hash, a.item_count
             FROM albums a
             LEFT JOIN media m ON m.id = a.cover_media_id
             WHERE a.device_id = ?1
             ORDER BY a.item_count DESC, a.name COLLATE NOCASE ASC",
        )?;
        let rows = stmt
            .query_map(params![device_id], |row| {
                Ok(Album {
                    id: row.get(0)?,
                    device_id: DeviceId(row.get(1)?),
                    name: row.get(2)?,
                    path: row.get(3)?,
                    cover_media_id: row.get(4)?,
                    cover_hash: row.get(5)?,
                    item_count: row.get::<_, i64>(6)?.max(0) as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Load a single full media record by ID.
    pub fn get_item(&self, media_id: i64) -> Result<Option<MediaItem>, IndexError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT m.id, m.device_id, m.remote_id, m.path, m.filename, m.kind, m.size,
                        m.taken_at, m.modified_at, m.width, m.height, m.duration_ms,
                        m.album_id, COALESCE(a.name, 'Root'), m.hash, m.thumb_state, m.is_favorite
                 FROM media m
                 LEFT JOIN albums a ON a.id = m.album_id
                 WHERE m.id = ?1",
                params![media_id],
                |row| {
                    Ok(MediaItem {
                        id: row.get(0)?,
                        device_id: DeviceId(row.get(1)?),
                        remote_id: RemoteId(row.get(2)?),
                        path: row.get(3)?,
                        filename: row.get(4)?,
                        kind: MediaKind::parse(&row.get::<_, String>(5)?),
                        size: row.get::<_, i64>(6)?.max(0) as u64,
                        taken_at: row.get(7)?,
                        modified_at: row.get(8)?,
                        width: row.get::<_, Option<i64>>(9)?.map(|v| v.max(0) as u32),
                        height: row.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u32),
                        duration_ms: row.get::<_, Option<i64>>(11)?.map(|v| v.max(0) as u32),
                        album_id: row.get(12)?,
                        album_name: row.get(13)?,
                        hash: row.get(14)?,
                        thumb_state: ThumbState::from_i64(row.get(15)?),
                        is_favorite: row.get::<_, i64>(16)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Count total indexed media items for a device.
    pub fn count_media(&self, device_id: &str) -> Result<u64, IndexError> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM media WHERE device_id = ?1",
            params![device_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    /// Reset all cached thumbnail states to Pending (used when clearing the disk cache).
    pub fn reset_all_thumb_states(&self) -> Result<(), IndexError> {
        let conn = self.lock()?;
        conn.execute("UPDATE media SET thumb_state = 0", [])?;
        Ok(())
    }
}

/// Prepared media row for batched upsert.
#[derive(Debug, Clone)]
pub struct MediaUpsert {
    pub remote_id: String,
    pub path: String,
    pub filename: String,
    pub kind: MediaKind,
    pub size: u64,
    pub taken_at: Option<i64>,
    pub modified_at: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u32>,
    pub album_name: String,
    pub album_path: String,
    pub hash: String,
    pub thumb_state: ThumbState,
    pub is_favorite: bool,
}

fn configure_and_migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;

         CREATE TABLE IF NOT EXISTS devices (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             kind TEXT NOT NULL,
             last_seen INTEGER NOT NULL
         );

         CREATE TABLE IF NOT EXISTS albums (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
             name TEXT NOT NULL,
             path TEXT NOT NULL,
             cover_media_id INTEGER,
             item_count INTEGER NOT NULL DEFAULT 0,
             UNIQUE(device_id, path)
         );

         CREATE TABLE IF NOT EXISTS media (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
             remote_id TEXT NOT NULL,
             path TEXT NOT NULL,
             filename TEXT NOT NULL,
             kind TEXT NOT NULL CHECK(kind IN ('photo', 'video')),
             size INTEGER NOT NULL,
             taken_at INTEGER,
             modified_at INTEGER NOT NULL,
             width INTEGER,
             height INTEGER,
             duration_ms INTEGER,
             album_id INTEGER REFERENCES albums(id) ON DELETE SET NULL,
             hash TEXT NOT NULL,
             thumb_state INTEGER NOT NULL DEFAULT 0,
             is_favorite INTEGER NOT NULL DEFAULT 0,
             UNIQUE(device_id, path)
         );

         CREATE INDEX IF NOT EXISTS idx_media_device_taken
             ON media(device_id, taken_at DESC, id DESC);
         CREATE INDEX IF NOT EXISTS idx_media_device_kind_taken
             ON media(device_id, kind, taken_at DESC, id DESC);
         CREATE INDEX IF NOT EXISTS idx_media_album_taken
             ON media(album_id, taken_at DESC, id DESC);
         CREATE INDEX IF NOT EXISTS idx_media_device_hash
             ON media(device_id, hash);",
    )?;

    // Idempotent v1.1 migration: add `deleted_at` column for soft Recycle Bin support.
    let mut has_deleted_at = false;
    {
        let mut stmt = conn.prepare("PRAGMA table_info(media)")?;
        let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for name in names.flatten() {
            if name == "deleted_at" {
                has_deleted_at = true;
                break;
            }
        }
    }
    if !has_deleted_at {
        conn.execute("ALTER TABLE media ADD COLUMN deleted_at INTEGER", [])?;
    }
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_media_deleted ON media(device_id, deleted_at)",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_device_last_seen_updates_timestamp() -> Result<(), IndexError> {
        let db = IndexDb::open_in_memory()?;
        let info = DeviceInfo {
            id: DeviceId("dev-1".to_string()),
            name: "Test Phone".to_string(),
            kind: DeviceKind::Android,
            transport_name: "wpd".to_string(),
            supports_favorites: false,
            read_only_note: String::new(),
        };
        db.upsert_device(&info, 1_000)?;
        db.touch_device_last_seen("dev-1", 2_500)?;
        let devices = db.list_devices()?;
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].last_seen, 2_500);
        Ok(())
    }
}
