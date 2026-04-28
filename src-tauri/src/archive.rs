//! Site manifest format `ant-site/1` — JSON index for multi-file static apps.
//!
//! Wire form: top-level JSON (no encryption — encryption belongs to the
//! upload pipeline; the manifest itself is stored as a regular blob). Files
//! reference further blobs by 32-byte XOR address (hex), or inline base64
//! for tiny assets.

use crate::error::{AppError, AppResult, parse_xor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MIME_MANIFEST: &str = "application/x.ant-site-manifest+json";
pub const SCHEMA_V1: &str = "ant-site/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub schema:       String,
    pub entry:        String,
    #[serde(default)]
    pub default_mime: Option<String>,
    pub files:        BTreeMap<String, ManifestEntry>,
    #[serde(default)]
    pub meta:         BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ManifestEntry {
    Linked {
        xor:  String,
        #[serde(default)]
        mime: Option<String>,
    },
    Inline {
        inline: String, // base64
        #[serde(default)]
        mime:   Option<String>,
    },
    Redirect {
        redirect: String,
    },
}

impl Manifest {
    pub fn new(entry: impl Into<String>) -> Self {
        Self {
            schema:       SCHEMA_V1.to_string(),
            entry:        entry.into(),
            default_mime: None,
            files:        BTreeMap::new(),
            meta:         BTreeMap::new(),
        }
    }

    pub fn try_parse(bytes: &[u8]) -> Option<Self> {
        let m: Manifest = serde_json::from_slice(bytes).ok()?;
        if m.schema != SCHEMA_V1 {
            return None;
        }
        Some(m)
    }

    pub fn lookup(&self, path: &str) -> AppResult<&ManifestEntry> {
        // Normalize: ensure leading slash, drop query/fragment.
        let p = normalize_path(path);
        let key = if self.files.contains_key(&p) {
            p
        } else if p == "/" {
            self.entry.clone()
        } else {
            return Err(AppError::not_found(format!(
                "manifest path not found: {p}"
            )));
        };
        self.files
            .get(&key)
            .ok_or_else(|| AppError::not_found(format!("manifest entry: {key}")))
    }

    pub fn resolved_xor(entry: &ManifestEntry) -> AppResult<Option<[u8; 32]>> {
        match entry {
            ManifestEntry::Linked { xor, .. } => Ok(Some(parse_xor(xor)?)),
            _ => Ok(None),
        }
    }

    pub fn mime_of(entry: &ManifestEntry, path: &str) -> String {
        match entry {
            ManifestEntry::Linked { mime: Some(m), .. } => m.clone(),
            ManifestEntry::Inline { mime: Some(m), .. } => m.clone(),
            _ => mime_guess::from_path(path)
                .first_or_octet_stream()
                .essence_str()
                .to_string(),
        }
    }
}

pub fn normalize_path(input: &str) -> String {
    let mut s = input.split(['?', '#']).next().unwrap_or("").to_string();
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    if s.is_empty() {
        s.push('/');
    }
    s
}
