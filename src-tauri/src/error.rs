use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("invalid URI: {0}")]
    InvalidUri(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("network backend disabled — rebuild with --features antnet-real")]
    NoNetwork,

    #[error("network: {0}")]
    Net(String),

    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("cache: {0}")]
    Cache(String),

    #[error("manifest: {0}")]
    Manifest(String),

    #[error("wallet: {0}")]
    Wallet(String),

    #[error("password too weak: {0}")]
    WeakPassword(String),

    #[error("settings: {0}")]
    Settings(String),

    #[error("unauthorized origin: {0}")]
    Unauthorized(String),

    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl AppError {
    pub fn not_found(s: impl Into<String>) -> Self {
        Self::NotFound(s.into())
    }
    pub fn invalid(s: impl Into<String>) -> Self {
        Self::InvalidUri(s.into())
    }
    pub fn cache(s: impl Into<String>) -> Self {
        Self::Cache(s.into())
    }
    pub fn manifest(s: impl Into<String>) -> Self {
        Self::Manifest(s.into())
    }
    pub fn wallet(s: impl Into<String>) -> Self {
        Self::Wallet(s.into())
    }
    pub fn settings(s: impl Into<String>) -> Self {
        Self::Settings(s.into())
    }
}

// Tauri's IPC layer needs a Serialize impl on command errors.
impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

// Helpers for parsing 32-byte XOR addresses from hex.
pub fn parse_xor(hex_str: &str) -> AppResult<[u8; 32]> {
    let s = hex_str.trim().trim_start_matches("0x");
    if s.len() != 64 {
        return Err(AppError::invalid(format!(
            "expected 64-char hex XOR address, got {}",
            s.len()
        )));
    }
    let mut out = [0u8; 32];
    hex::decode_to_slice(s, &mut out)
        .map_err(|e| AppError::invalid(format!("not valid hex: {e}")))?;
    Ok(out)
}

pub fn xor_to_hex(xor: &[u8; 32]) -> String {
    hex::encode(xor)
}
