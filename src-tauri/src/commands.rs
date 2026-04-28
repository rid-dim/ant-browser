//! Tauri IPC commands. The frontend chrome (address bar, settings sheet,
//! upload dialog) talks to the Rust backend exclusively through these.

use crate::antnet::AntNet;
use crate::cache::{BlobCache, CacheStats};
use crate::error::{AppError, AppResult};
use crate::preview::{self, UploadPreview};
use crate::settings::{Settings, SettingsStore};
use crate::upload::{self, UploadResult};
use crate::wallet::WalletStore;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

#[derive(Clone)]
pub struct AppCtx {
    pub net:       AntNet,
    pub cache:     BlobCache,
    pub wallet:    Arc<WalletStore>,
    pub settings:  SettingsStore,
}

#[tauri::command]
pub async fn settings_get(ctx: State<'_, AppCtx>) -> AppResult<Settings> {
    Ok(ctx.settings.get())
}

#[tauri::command]
pub async fn settings_set(ctx: State<'_, AppCtx>, settings: Settings) -> AppResult<()> {
    ctx.cache.set_budget(settings.cache_max_mb);
    ctx.cache.set_ttl(settings.cache_ttl_days);
    ctx.settings.set(settings)?;
    Ok(())
}

#[tauri::command]
pub async fn cache_stats(ctx: State<'_, AppCtx>) -> AppResult<CacheStats> {
    ctx.cache.stats()
}

#[tauri::command]
pub async fn cache_purge(ctx: State<'_, AppCtx>) -> AppResult<()> {
    ctx.cache.purge_all()
}

#[tauri::command]
pub async fn wallet_exists(ctx: State<'_, AppCtx>) -> AppResult<bool> {
    Ok(ctx.wallet.exists())
}

#[tauri::command]
pub async fn wallet_import(
    ctx: State<'_, AppCtx>,
    privkey: String,
    password: String,
) -> AppResult<()> {
    ctx.wallet.import(&privkey, &password)
}

#[tauri::command]
pub async fn wallet_forget(ctx: State<'_, AppCtx>) -> AppResult<()> {
    ctx.wallet.forget()
}

#[tauri::command]
pub async fn upload_preview(_ctx: State<'_, AppCtx>, path: String) -> AppResult<UploadPreview> {
    preview::analyze(Path::new(&path))
}

#[tauri::command]
pub async fn upload_file(
    ctx: State<'_, AppCtx>,
    path: String,
    password: String,
) -> AppResult<UploadResult> {
    let pk = ctx.wallet.unlock(&password)?;
    upload::upload_file(&ctx.net, &pk, &PathBuf::from(path)).await
}

#[tauri::command]
pub async fn upload_dir(
    ctx: State<'_, AppCtx>,
    path: String,
    password: String,
) -> AppResult<UploadResult> {
    let pk = ctx.wallet.unlock(&password)?;
    upload::upload_dir(&ctx.net, &pk, &PathBuf::from(path)).await
}

/// Echoes whether the currently configured backend is the dev-stub or real.
#[tauri::command]
pub async fn backend_kind(ctx: State<'_, AppCtx>) -> AppResult<&'static str> {
    Ok(match &ctx.net {
        AntNet::Stub(_) => "stub",
        #[cfg(feature = "antnet-real")]
        AntNet::Real(_) => "real",
    })
}

/// Human-readable description of the currently active backend, for the UI.
#[tauri::command]
pub async fn backend_label(ctx: State<'_, AppCtx>) -> AppResult<String> {
    let s = ctx.settings.get();
    let kind = match &ctx.net {
        AntNet::Stub(_) => "stub (FS dev mock — restart with Mainnet to go online)".to_string(),
        #[cfg(feature = "antnet-real")]
        AntNet::Real(_) => match s.network {
            crate::settings::NetworkChoice::Mainnet => "Autonomi mainnet · Arbitrum One".to_string(),
            crate::settings::NetworkChoice::Devnet  => "Autonomi devnet · loopback".to_string(),
            crate::settings::NetworkChoice::Custom  => "Autonomi · custom peers".to_string(),
            crate::settings::NetworkChoice::Stub    => "stub".to_string(),
        },
    };
    Ok(kind)
}

#[tauri::command]
pub async fn ping() -> AppResult<&'static str> {
    Ok("pong")
}

// Helper for the lib.rs setup hook to avoid touching State<'_, AppCtx>.
pub fn ctx_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, AppError> {
    use tauri::Manager;
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::settings(format!("app_data_dir: {e}")))
}
