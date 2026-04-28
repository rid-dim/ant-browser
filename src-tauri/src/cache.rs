//! Blob cache: content-addressed by 32-byte XOR. Bytes live flat on disk under
//! `<root>/<aa>/<rest-of-xor>`; an embedded redb keeps an LRU index.

use crate::error::{AppError, AppResult};
use redb::{Database, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

const META: TableDefinition<&[u8], &[u8]> = TableDefinition::new("meta");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub size:        u64,
    pub created:     u64, // unix seconds
    pub last_access: u64, // unix seconds
    pub mime:        Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub bytes:   u64,
    pub entries: u64,
    pub root:    String,
}

#[derive(Clone)]
pub struct BlobCache {
    root:        PathBuf,
    db:          Arc<Database>,
    max_bytes:   Arc<RwLock<u64>>,
    ttl_seconds: Arc<RwLock<u64>>, // 0 = no TTL
}

impl BlobCache {
    pub fn open(root: PathBuf, max_mb: u64, ttl_days: u64) -> AppResult<Self> {
        std::fs::create_dir_all(&root)?;
        let db_path = root.join("index.redb");
        let db = Database::create(&db_path)
            .map_err(|e| AppError::cache(format!("open redb: {e}")))?;
        // Ensure the table exists.
        let txn = db
            .begin_write()
            .map_err(|e| AppError::cache(format!("begin write: {e}")))?;
        {
            let _t = txn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
        }
        txn.commit()
            .map_err(|e| AppError::cache(format!("commit: {e}")))?;
        Ok(Self {
            root,
            db: Arc::new(db),
            max_bytes:   Arc::new(RwLock::new(max_mb.saturating_mul(1024 * 1024))),
            ttl_seconds: Arc::new(RwLock::new(ttl_days.saturating_mul(86_400))),
        })
    }

    fn blob_path(&self, xor: &[u8; 32]) -> PathBuf {
        let hex = hex::encode(xor);
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    pub fn get(&self, xor: &[u8; 32]) -> AppResult<Option<(Vec<u8>, Option<String>)>> {
        let path = self.blob_path(xor);
        if !path.exists() {
            return Ok(None);
        }

        let entry_opt = {
            let rtxn = self
                .db
                .begin_read()
                .map_err(|e| AppError::cache(format!("begin read: {e}")))?;
            let table = rtxn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
            match table
                .get(&xor[..])
                .map_err(|e| AppError::cache(format!("get: {e}")))?
            {
                Some(v) => Some(decode_entry(v.value())?),
                None => None,
            }
        };

        let Some(mut entry) = entry_opt else { return Ok(None) };

        // TTL check
        let ttl = *self.ttl_seconds.read().unwrap();
        if ttl > 0 && now_secs().saturating_sub(entry.created) > ttl {
            self.delete(xor)?;
            return Ok(None);
        }

        let bytes = std::fs::read(&path)?;
        entry.last_access = now_secs();
        self.write_entry(xor, &entry)?;
        Ok(Some((bytes, entry.mime)))
    }

    pub fn put(&self, xor: &[u8; 32], data: &[u8], mime: Option<String>) -> AppResult<()> {
        let path = self.blob_path(xor);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, data)?;
        let now = now_secs();
        let entry = Entry {
            size:        data.len() as u64,
            created:     now,
            last_access: now,
            mime,
        };
        self.write_entry(xor, &entry)?;
        self.evict_if_over_budget()?;
        Ok(())
    }

    pub fn delete(&self, xor: &[u8; 32]) -> AppResult<()> {
        let path = self.blob_path(xor);
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        let txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::cache(format!("begin write: {e}")))?;
        {
            let mut t = txn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
            t.remove(&xor[..])
                .map_err(|e| AppError::cache(format!("remove: {e}")))?;
        }
        txn.commit()
            .map_err(|e| AppError::cache(format!("commit: {e}")))?;
        Ok(())
    }

    pub fn purge_all(&self) -> AppResult<()> {
        let _ = std::fs::remove_dir_all(&self.root);
        std::fs::create_dir_all(&self.root)?;
        // Recreate redb (was inside `root`).
        let db_path = self.root.join("index.redb");
        let db = Database::create(&db_path)
            .map_err(|e| AppError::cache(format!("recreate db: {e}")))?;
        let txn = db
            .begin_write()
            .map_err(|e| AppError::cache(format!("begin write: {e}")))?;
        {
            let _t = txn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
        }
        txn.commit()
            .map_err(|e| AppError::cache(format!("commit: {e}")))?;
        // We can't replace `self.db` here without &mut self; in practice the
        // process keeps the old handle pointing at the now-recreated file.
        // Callers should treat purge_all as a "restart-effective" op.
        Ok(())
    }

    pub fn stats(&self) -> AppResult<CacheStats> {
        let rtxn = self
            .db
            .begin_read()
            .map_err(|e| AppError::cache(format!("begin read: {e}")))?;
        let table = rtxn
            .open_table(META)
            .map_err(|e| AppError::cache(format!("open table: {e}")))?;
        let mut bytes = 0u64;
        let mut entries = 0u64;
        for kv in table.iter().map_err(|e| AppError::cache(format!("iter: {e}")))? {
            let (_k, v) = kv.map_err(|e| AppError::cache(format!("kv: {e}")))?;
            let e = decode_entry(v.value())?;
            bytes += e.size;
            entries += 1;
        }
        Ok(CacheStats {
            bytes,
            entries,
            root: self.root.display().to_string(),
        })
    }

    pub fn set_budget(&self, max_mb: u64) {
        *self.max_bytes.write().unwrap() = max_mb.saturating_mul(1024 * 1024);
    }
    pub fn set_ttl(&self, ttl_days: u64) {
        *self.ttl_seconds.write().unwrap() = ttl_days.saturating_mul(86_400);
    }

    fn write_entry(&self, xor: &[u8; 32], entry: &Entry) -> AppResult<()> {
        let txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::cache(format!("begin write: {e}")))?;
        {
            let mut t = txn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
            let v = encode_entry(entry);
            t.insert(&xor[..], v.as_slice())
                .map_err(|e| AppError::cache(format!("insert: {e}")))?;
        }
        txn.commit()
            .map_err(|e| AppError::cache(format!("commit: {e}")))?;
        Ok(())
    }

    fn evict_if_over_budget(&self) -> AppResult<()> {
        let max = *self.max_bytes.read().unwrap();
        if max == 0 {
            return Ok(());
        }
        let stats = self.stats()?;
        if stats.bytes <= max {
            return Ok(());
        }

        let mut victims: Vec<([u8; 32], Entry)> = Vec::new();
        {
            let rtxn = self
                .db
                .begin_read()
                .map_err(|e| AppError::cache(format!("begin read: {e}")))?;
            let table = rtxn
                .open_table(META)
                .map_err(|e| AppError::cache(format!("open table: {e}")))?;
            for kv in table.iter().map_err(|e| AppError::cache(format!("iter: {e}")))? {
                let (k, v) = kv.map_err(|e| AppError::cache(format!("kv: {e}")))?;
                let key = k.value();
                if key.len() != 32 {
                    continue;
                }
                let mut xor = [0u8; 32];
                xor.copy_from_slice(key);
                let e = decode_entry(v.value())?;
                victims.push((xor, e));
            }
        }
        // LRU: oldest last_access first.
        victims.sort_by_key(|(_, e)| e.last_access);

        let mut total = stats.bytes;
        for (xor, e) in victims {
            if total <= max {
                break;
            }
            self.delete(&xor)?;
            total = total.saturating_sub(e.size);
        }
        Ok(())
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn encode_entry(e: &Entry) -> Vec<u8> {
    serde_json::to_vec(e).expect("Entry serializes")
}

fn decode_entry(b: &[u8]) -> AppResult<Entry> {
    serde_json::from_slice::<Entry>(b)
        .map_err(|e| AppError::cache(format!("decode entry: {e}")))
}
