use crate::models::{
    CacheStats, ChannelItem, ChatMessage, ConversationItem, NativeSettings, PostItem, SpaceItem,
    SpaceMember, StoredSession,
};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("nebron-native");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn media_cache_dir() -> PathBuf {
    let dir = app_data_dir().join("media-cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn session_file_path() -> PathBuf {
    app_data_dir().join("session.json")
}

fn settings_file_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

pub fn load_session() -> Option<StoredSession> {
    let raw = fs::read_to_string(session_file_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_session(session: &StoredSession) -> Result<(), String> {
    let path = session_file_path();
    let json = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn clear_session() {
    let _ = fs::remove_file(session_file_path());
}

pub fn load_settings() -> NativeSettings {
    fs::read_to_string(settings_file_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &NativeSettings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(settings_file_path(), json).map_err(|e| e.to_string())
}

pub fn media_disk_path(url: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    media_cache_dir().join(format!("{}.img", &hex[..32]))
}

#[derive(Clone)]
pub struct LocalCache {
    db_path: PathBuf,
    conn: Arc<Mutex<Connection>>,
}

impl LocalCache {
    pub fn open() -> Result<Self, String> {
        let db_path = app_data_dir().join("cache.sqlite");
        let conn = Connection::open(&db_path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS kv_cache (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS feed_cache (
                id TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS spaces_cache (
                id TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS conversations_cache (
                id TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages_cache (
                conversation_id TEXT NOT NULL,
                id TEXT NOT NULL,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (conversation_id, id)
            );
            CREATE INDEX IF NOT EXISTS idx_messages_conv ON messages_cache(conversation_id, updated_at);
            CREATE TABLE IF NOT EXISTS channels_cache (
                space_id TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS members_cache (
                space_id TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            "#,
        )
        .map_err(|e| e.to_string())?;

        Ok(Self {
            db_path,
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn now_ts() -> i64 {
        chrono::Utc::now().timestamp()
    }

    pub fn set_feed(&self, posts: &[PostItem]) {
        let Ok(mut conn) = self.conn.lock() else {
            return;
        };
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute("DELETE FROM feed_cache", []);
        let now = Self::now_ts();
        if let Ok(mut stmt) =
            tx.prepare("INSERT OR REPLACE INTO feed_cache (id, payload, updated_at) VALUES (?1, ?2, ?3)")
        {
            for p in posts {
                if p.id.is_empty() {
                    continue;
                }
                if let Ok(json) = serde_json::to_string(p) {
                    let _ = stmt.execute(params![p.id, json, now]);
                }
            }
        }
        let _ = tx.commit();
    }

    pub fn get_feed(&self) -> Vec<PostItem> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare("SELECT payload FROM feed_cache ORDER BY rowid ASC LIMIT 100") else {
            return Vec::new();
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .ok()
            .map(|iter| {
                iter.flatten()
                    .filter_map(|s| serde_json::from_str::<PostItem>(&s).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_spaces(&self, spaces: &[SpaceItem]) {
        let Ok(mut conn) = self.conn.lock() else {
            return;
        };
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute("DELETE FROM spaces_cache", []);
        let now = Self::now_ts();
        if let Ok(mut stmt) = tx.prepare(
            "INSERT OR REPLACE INTO spaces_cache (id, payload, updated_at) VALUES (?1, ?2, ?3)",
        ) {
            for s in spaces {
                if s.id.is_empty() {
                    continue;
                }
                if let Ok(json) = serde_json::to_string(s) {
                    let _ = stmt.execute(params![s.id, json, now]);
                }
            }
        }
        let _ = tx.commit();
    }

    pub fn get_spaces(&self) -> Vec<SpaceItem> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT payload FROM spaces_cache ORDER BY rowid ASC LIMIT 200")
        else {
            return Vec::new();
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .ok()
            .map(|iter| {
                iter.flatten()
                    .filter_map(|s| serde_json::from_str::<SpaceItem>(&s).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_conversations(&self, items: &[ConversationItem]) {
        let Ok(mut conn) = self.conn.lock() else {
            return;
        };
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute("DELETE FROM conversations_cache", []);
        let now = Self::now_ts();
        if let Ok(mut stmt) = tx.prepare(
            "INSERT OR REPLACE INTO conversations_cache (id, payload, updated_at) VALUES (?1, ?2, ?3)",
        ) {
            for c in items {
                if c.id.is_empty() {
                    continue;
                }
                if let Ok(json) = serde_json::to_string(c) {
                    let _ = stmt.execute(params![c.id, json, now]);
                }
            }
        }
        let _ = tx.commit();
    }

    pub fn get_conversations(&self) -> Vec<ConversationItem> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT payload FROM conversations_cache ORDER BY rowid ASC LIMIT 200")
        else {
            return Vec::new();
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .ok()
            .map(|iter| {
                iter.flatten()
                    .filter_map(|s| serde_json::from_str::<ConversationItem>(&s).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_messages(&self, conversation_id: &str, messages: &[ChatMessage]) {
        let Ok(mut conn) = self.conn.lock() else {
            return;
        };
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let _ = tx.execute(
            "DELETE FROM messages_cache WHERE conversation_id = ?1",
            params![conversation_id],
        );
        let now = Self::now_ts();
        if let Ok(mut stmt) = tx.prepare(
            "INSERT OR REPLACE INTO messages_cache (conversation_id, id, payload, updated_at) VALUES (?1, ?2, ?3, ?4)",
        ) {
            for (idx, m) in messages.iter().enumerate() {
                if m.id.is_empty() {
                    continue;
                }
                if let Ok(json) = serde_json::to_string(m) {
                    let _ = stmt.execute(params![conversation_id, m.id, json, now + idx as i64]);
                }
            }
        }
        let _ = tx.commit();
    }

    pub fn get_messages(&self, conversation_id: &str) -> Vec<ChatMessage> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT payload FROM messages_cache WHERE conversation_id = ?1 ORDER BY updated_at ASC LIMIT 200",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![conversation_id], |row| row.get::<_, String>(0))
            .ok()
            .map(|iter| {
                iter.flatten()
                    .filter_map(|s| serde_json::from_str::<ChatMessage>(&s).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn upsert_message(&self, conversation_id: &str, msg: &ChatMessage) {
        if msg.id.is_empty() {
            return;
        }
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        if let Ok(json) = serde_json::to_string(msg) {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO messages_cache (conversation_id, id, payload, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![conversation_id, msg.id, json, Self::now_ts()],
            );
        }
    }

    pub fn set_channels(&self, space_id: &str, channels: &[ChannelItem]) {
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        if let Ok(json) = serde_json::to_string(channels) {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO channels_cache (space_id, payload, updated_at) VALUES (?1, ?2, ?3)",
                params![space_id, json, Self::now_ts()],
            );
        }
    }

    pub fn get_channels(&self, space_id: &str) -> Vec<ChannelItem> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        conn.query_row(
            "SELECT payload FROM channels_cache WHERE space_id = ?1",
            params![space_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
    }

    pub fn set_members(&self, space_id: &str, members: &[SpaceMember]) {
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        if let Ok(json) = serde_json::to_string(members) {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO members_cache (space_id, payload, updated_at) VALUES (?1, ?2, ?3)",
                params![space_id, json, Self::now_ts()],
            );
        }
    }

    pub fn get_members(&self, space_id: &str) -> Vec<SpaceMember> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        conn.query_row(
            "SELECT payload FROM members_cache WHERE space_id = ?1",
            params![space_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
    }

    pub fn delete_message(&self, conversation_id: &str, message_id: &str) {
        let Ok(conn) = self.conn.lock() else {
            return;
        };
        let _ = conn.execute(
            "DELETE FROM messages_cache WHERE conversation_id = ?1 AND id = ?2",
            params![conversation_id, message_id],
        );
    }

    pub fn stats(&self) -> CacheStats {
        let mut s = CacheStats::default();
        if let Ok(conn) = self.conn.lock() {
            s.kv_entries = conn
                .query_row("SELECT COUNT(*) FROM kv_cache", [], |r| r.get(0))
                .unwrap_or(0);
            s.feed_entries = conn
                .query_row("SELECT COUNT(*) FROM feed_cache", [], |r| r.get(0))
                .unwrap_or(0);
            s.spaces_entries = conn
                .query_row("SELECT COUNT(*) FROM spaces_cache", [], |r| r.get(0))
                .unwrap_or(0);
            s.conversations_entries = conn
                .query_row("SELECT COUNT(*) FROM conversations_cache", [], |r| r.get(0))
                .unwrap_or(0);
            s.messages_entries = conn
                .query_row("SELECT COUNT(*) FROM messages_cache", [], |r| r.get(0))
                .unwrap_or(0);
        }
        s.db_bytes = fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        if let Ok(read) = fs::read_dir(media_cache_dir()) {
            for entry in read.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        s.media_files += 1;
                        s.media_bytes += meta.len();
                    }
                }
            }
        }
        s
    }

    pub fn clear_all(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch(
                "DELETE FROM kv_cache; DELETE FROM feed_cache; DELETE FROM spaces_cache; DELETE FROM conversations_cache; DELETE FROM messages_cache; DELETE FROM channels_cache; DELETE FROM members_cache;",
            );
        }
        if let Ok(read) = fs::read_dir(media_cache_dir()) {
            for entry in read.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}
