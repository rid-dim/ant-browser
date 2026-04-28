//! Local encrypted wallet keystore.
//!
//! Layout (under `<data_dir>/wallet/`):
//!   key.enc       salt(16) || nonce(12) || ChaCha20-Poly1305(privkey-hex)
//!
//! KDF: Argon2id with sane defaults.  AEAD: ChaCha20-Poly1305.
//!
//! The decrypted private key is wrapped in a zeroize-on-drop buffer so it
//! never lingers in memory after the upload that needed it.

use crate::error::{AppError, AppResult};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Key, Nonce,
};
use rand::RngCore;
use std::path::PathBuf;
use zeroize::{Zeroize, Zeroizing};

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const MIN_PASSWORD_LEN: usize = 12;

pub struct WalletStore {
    root: PathBuf, // <data_dir>/wallet
}

impl WalletStore {
    pub fn new(data_dir: &PathBuf) -> Self {
        Self {
            root: data_dir.join("wallet"),
        }
    }

    pub fn key_file(&self) -> PathBuf {
        self.root.join("key.enc")
    }

    pub fn exists(&self) -> bool {
        self.key_file().exists()
    }

    pub fn forget(&self) -> AppResult<()> {
        if self.key_file().exists() {
            std::fs::remove_file(self.key_file())?;
        }
        Ok(())
    }

    /// Save a private key (hex, no `0x`) encrypted with the given password.
    pub fn import(&self, privkey_hex: &str, password: &str) -> AppResult<()> {
        validate_password(password)?;
        let pk = privkey_hex.trim().trim_start_matches("0x");
        if pk.len() != 64 {
            return Err(AppError::wallet(format!(
                "private key must be 64 hex chars, got {}",
                pk.len()
            )));
        }
        // Sanity: pure hex.
        let _ = hex::decode(pk).map_err(|e| AppError::wallet(format!("bad hex: {e}")))?;

        std::fs::create_dir_all(&self.root)?;

        let mut salt = [0u8; SALT_LEN];
        rand::thread_rng().fill_bytes(&mut salt);
        let key = derive_key(password.as_bytes(), &salt)?;

        let mut nonce = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce);

        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: pk.as_bytes(),
                    aad: b"ant-browser-wallet/v1",
                },
            )
            .map_err(|e| AppError::wallet(format!("encrypt: {e}")))?;

        let mut blob = Vec::with_capacity(SALT_LEN + NONCE_LEN + ct.len());
        blob.extend_from_slice(&salt);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ct);
        std::fs::write(self.key_file(), &blob)?;
        Ok(())
    }

    /// Decrypt the stored key. The returned String zeroizes on drop.
    pub fn unlock(&self, password: &str) -> AppResult<Zeroizing<String>> {
        let blob = std::fs::read(self.key_file())?;
        if blob.len() < SALT_LEN + NONCE_LEN + 16 {
            return Err(AppError::wallet("ciphertext too short"));
        }
        let salt = &blob[..SALT_LEN];
        let nonce = &blob[SALT_LEN..SALT_LEN + NONCE_LEN];
        let ct = &blob[SALT_LEN + NONCE_LEN..];

        let key = derive_key(password.as_bytes(), salt)?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
        let pt = cipher
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: ct,
                    aad: b"ant-browser-wallet/v1",
                },
            )
            .map_err(|_| AppError::wallet("decrypt failed (wrong password?)"))?;
        let mut s = String::from_utf8(pt).map_err(|e| AppError::wallet(format!("utf8: {e}")))?;
        let out = Zeroizing::new(s.clone());
        s.zeroize();
        Ok(out)
    }
}

fn derive_key(password: &[u8], salt: &[u8]) -> AppResult<[u8; KEY_LEN]> {
    let params = Params::new(
        /* m_cost (KiB) */ 64 * 1024,
        /* t_cost      */ 3,
        /* p_cost      */ 1,
        Some(KEY_LEN),
    )
    .map_err(|e| AppError::wallet(format!("argon2 params: {e}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(password, salt, &mut out)
        .map_err(|e| AppError::wallet(format!("argon2 derive: {e}")))?;
    Ok(out)
}

fn validate_password(password: &str) -> AppResult<()> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(AppError::WeakPassword(format!(
            "minimum length is {MIN_PASSWORD_LEN}"
        )));
    }
    let has_lower = password.chars().any(|c| c.is_ascii_lowercase());
    let has_upper = password.chars().any(|c| c.is_ascii_uppercase());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    let has_other = password.chars().any(|c| !c.is_ascii_alphanumeric());
    let classes = [has_lower, has_upper, has_digit, has_other]
        .iter()
        .filter(|b| **b)
        .count();
    if classes < 3 {
        return Err(AppError::WeakPassword(
            "use at least three of: lowercase, uppercase, digit, symbol".into(),
        ));
    }
    Ok(())
}
