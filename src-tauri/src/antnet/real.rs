//! Real ant-core wrapper. Mirrors `ant-git/src/antclient.rs`. Only compiled
//! with `--features antnet-real`.
//!
//! Defaults to Autonomi 2.0 **mainnet** with bootstrap peers baked in
//! (same set as `ant-git/src/bin/git-remote-ant.rs`).

use crate::error::{AppError, AppResult};
use ant_core::data::{Client, ClientConfig, EvmNetwork, PaymentMode, Wallet};
use bytes::Bytes;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Built-in fallback bootstrap peers for Autonomi 2.0 mainnet.
/// Source: `ant-git/src/bin/git-remote-ant.rs` (which sources from
/// WithAutonomi/ant-cli's bootstrap_peers.toml). Keep in sync.
pub const DEFAULT_MAINNET_BOOTSTRAP: &[&str] = &[
    "207.148.94.42:10000",
    "45.77.50.10:10000",
    "66.135.23.83:10000",
    "149.248.9.2:10000",
    "49.12.119.240:10000",
    "5.161.25.133:10000",
    "18.228.202.183:10000",
];

#[derive(Debug, Clone, Copy)]
pub enum EvmNetworkChoice {
    ArbitrumOne,
    ArbitrumSepolia,
}

impl EvmNetworkChoice {
    fn to_ant_core(self) -> EvmNetwork {
        match self {
            Self::ArbitrumOne     => EvmNetwork::ArbitrumOne,
            Self::ArbitrumSepolia => EvmNetwork::ArbitrumSepoliaTest,
        }
    }
}

/// Parse a list of `host:port` strings into SocketAddrs. Empty list returns
/// an empty Vec; caller decides whether that's an error.
pub fn parse_peers(items: &[String]) -> AppResult<Vec<SocketAddr>> {
    items
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<SocketAddr>()
                .map_err(|e| AppError::settings(format!("bad bootstrap peer {s}: {e}")))
        })
        .collect()
}

pub fn default_mainnet_peers() -> AppResult<Vec<SocketAddr>> {
    DEFAULT_MAINNET_BOOTSTRAP
        .iter()
        .map(|s| {
            s.parse::<SocketAddr>()
                .map_err(|e| AppError::settings(format!("bad default peer {s}: {e}")))
        })
        .collect()
}

#[derive(Clone)]
pub struct RealNet {
    inner: Arc<Mutex<Option<Client>>>,
    bootstrap: Vec<SocketAddr>,
    allow_loopback: bool,
    network: EvmNetworkChoice,
}

impl RealNet {
    pub fn new(
        bootstrap: Vec<SocketAddr>,
        allow_loopback: bool,
        network: EvmNetworkChoice,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
            bootstrap,
            allow_loopback,
            network,
        }
    }

    async fn connect_now(&self) -> AppResult<Client> {
        tracing::info!(
            peers = self.bootstrap.len(),
            allow_loopback = self.allow_loopback,
            "connecting to ant-core network"
        );
        let mut cfg = ClientConfig::default();
        cfg.allow_loopback = self.allow_loopback;
        Client::connect(&self.bootstrap, cfg)
            .await
            .map_err(|e| AppError::Net(format!("Client::connect: {e}")))
    }

    pub async fn fetch_blob(&self, xor: &[u8; 32]) -> AppResult<Vec<u8>> {
        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            *guard = Some(self.connect_now().await?);
        }
        let client = guard.as_ref().expect("ensured above");
        let dm = client
            .data_map_fetch(xor)
            .await
            .map_err(|e| AppError::Net(format!("data_map_fetch: {e}")))?;
        let bytes = client
            .data_download(&dm)
            .await
            .map_err(|e| AppError::Net(format!("data_download: {e}")))?;
        Ok(bytes.to_vec())
    }

    pub async fn upload_blob(&self, blob: Vec<u8>, secret_hex: &str) -> AppResult<[u8; 32]> {
        let key = secret_hex.trim().trim_start_matches("0x");
        let wallet = Wallet::new_from_private_key(self.network.to_ant_core(), key)
            .map_err(|e| AppError::wallet(format!("wallet: {e}")))?;

        let mut guard = self.inner.lock().await;
        if guard.is_none() {
            *guard = Some(self.connect_now().await?);
        }
        // ant-core's Client doesn't implement Clone, and `with_wallet` consumes
        // self. So we move it out of the slot, attach the wallet, run the
        // upload, and store the wallet-attached client back. Future calls
        // (including fetches) reuse it; the next upload overwrites the wallet.
        let base = guard.take().expect("ensured above");
        let client = base.with_wallet(wallet);

        let res: AppResult<[u8; 32]> = async {
            client
                .approve_token_spend()
                .await
                .map_err(|e| AppError::Net(format!("approve_token_spend: {e}")))?;
            let upload = client
                .data_upload_with_mode(Bytes::from(blob), PaymentMode::Auto)
                .await
                .map_err(|e| AppError::Net(format!("data_upload_with_mode: {e}")))?;
            let addr = client
                .data_map_store(&upload.data_map)
                .await
                .map_err(|e| AppError::Net(format!("data_map_store: {e}")))?;
            Ok(addr)
        }
        .await;

        *guard = Some(client);
        res
    }
}
