//! Network backend for fetch/upload of opaque blobs.
//!
//! Two implementations behind a thin enum wrapper:
//!
//! - **Real** (default with feature `antnet-real`): thin wrapper over
//!   `ant-core`, modeled after `ant-git/src/antclient.rs`. Defaults to
//!   Autonomi 2.0 **mainnet** with built-in bootstrap peers + Arbitrum One.
//! - **Stub**: file-system mock under `<data_dir>/dev-blobs/<xor-hex>`.
//!   Used for offline UI / protocol work. Selected when settings.network
//!   is `Stub` *or* the build was made with `--no-default-features
//!   --features antnet-stub-only`.

use crate::error::{AppError, AppResult};
use crate::settings::{NetworkChoice, Settings};
use std::path::PathBuf;

pub mod stub;

#[cfg(feature = "antnet-real")]
pub mod real;

#[derive(Clone)]
pub enum AntNet {
    Stub(stub::StubNet),
    #[cfg(feature = "antnet-real")]
    Real(real::RealNet),
}

impl AntNet {
    pub fn stub(dev_blob_dir: PathBuf) -> Self {
        Self::Stub(stub::StubNet::new(dev_blob_dir))
    }

    /// Build the backend from user settings + a data dir for stub fallback.
    pub fn from_settings(settings: &Settings, data_dir: &PathBuf) -> AppResult<Self> {
        match settings.network {
            NetworkChoice::Stub => Ok(Self::stub(data_dir.join("dev-blobs"))),

            #[cfg(not(feature = "antnet-real"))]
            _ => {
                tracing::warn!(
                    "settings request real network but binary was built without `antnet-real`; \
                     falling back to stub"
                );
                Ok(Self::stub(data_dir.join("dev-blobs")))
            }

            #[cfg(feature = "antnet-real")]
            NetworkChoice::Mainnet => {
                let peers = real::default_mainnet_peers()?;
                Ok(Self::Real(real::RealNet::new(
                    peers,
                    /* allow_loopback */ false,
                    real::EvmNetworkChoice::ArbitrumOne,
                )))
            }

            #[cfg(feature = "antnet-real")]
            NetworkChoice::Devnet => {
                let peers = real::parse_peers(&settings.bootstrap_peers)?;
                if peers.is_empty() {
                    return Err(AppError::settings(
                        "devnet requires at least one bootstrap peer in settings",
                    ));
                }
                Ok(Self::Real(real::RealNet::new(
                    peers,
                    /* allow_loopback */ true,
                    real::EvmNetworkChoice::ArbitrumOne, // devnet payment tracking still uses an EVM net; user can override via Custom
                )))
            }

            #[cfg(feature = "antnet-real")]
            NetworkChoice::Custom => {
                let peers = real::parse_peers(&settings.bootstrap_peers)?;
                if peers.is_empty() {
                    return Err(AppError::settings(
                        "custom network requires at least one bootstrap peer",
                    ));
                }
                Ok(Self::Real(real::RealNet::new(
                    peers,
                    settings.allow_loopback,
                    real::EvmNetworkChoice::ArbitrumOne,
                )))
            }
        }
    }

    pub async fn fetch_blob(&self, xor: &[u8; 32]) -> AppResult<Vec<u8>> {
        match self {
            AntNet::Stub(s) => s.fetch_blob(xor).await,
            #[cfg(feature = "antnet-real")]
            AntNet::Real(r) => r.fetch_blob(xor).await,
        }
    }

    pub async fn upload_blob(&self, blob: Vec<u8>, secret_hex: &str) -> AppResult<[u8; 32]> {
        match self {
            AntNet::Stub(s) => s.upload_blob(blob, secret_hex).await,
            #[cfg(feature = "antnet-real")]
            AntNet::Real(r) => r.upload_blob(blob, secret_hex).await,
        }
    }
}
