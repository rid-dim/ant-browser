//! Persistent app settings: cache budget, sandbox toggles, bootstrap peers.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub cache_max_mb: u64,
    pub cache_ttl_days: u64, // 0 = never expire
    pub bootstrap_peers: Vec<String>,
    pub allow_loopback: bool,
    pub unsafe_clearnet: bool,
    pub network: NetworkChoice,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkChoice {
    /// Autonomi 2.0 production network on Arbitrum One. Default.
    Mainnet,
    /// Autonomi devnet (LocalDevnet); allows loopback peers.
    Devnet,
    /// User-provided bootstrap_peers + EVM RPC.
    Custom,
    /// FS-backed dev stub. No network at all. For offline UI/protocol work.
    Stub,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cache_max_mb:    500,
            cache_ttl_days:  0,
            bootstrap_peers: Vec::new(),
            allow_loopback:  false,
            unsafe_clearnet: false,
            network:         NetworkChoice::Mainnet,
        }
    }
}

#[derive(Clone)]
pub struct SettingsStore {
    path:  PathBuf,
    inner: Arc<RwLock<Settings>>,
}

impl SettingsStore {
    pub fn load(data_dir: &PathBuf) -> AppResult<Self> {
        let path = data_dir.join("settings.json");
        let inner = if path.exists() {
            let bytes = std::fs::read(&path)?;
            serde_json::from_slice::<Settings>(&bytes)
                .map_err(|e| AppError::settings(format!("parse: {e}")))?
        } else {
            std::fs::create_dir_all(data_dir)?;
            let s = Settings::default();
            std::fs::write(&path, serde_json::to_vec_pretty(&s).unwrap())?;
            s
        };
        Ok(Self {
            path,
            inner: Arc::new(RwLock::new(inner)),
        })
    }

    pub fn get(&self) -> Settings {
        self.inner.read().unwrap().clone()
    }

    pub fn set(&self, new_settings: Settings) -> AppResult<()> {
        let json = serde_json::to_vec_pretty(&new_settings)
            .map_err(|e| AppError::settings(format!("encode: {e}")))?;
        std::fs::write(&self.path, json)?;
        *self.inner.write().unwrap() = new_settings;
        Ok(())
    }

    pub fn unsafe_clearnet(&self) -> bool {
        self.inner.read().unwrap().unsafe_clearnet
    }
}
