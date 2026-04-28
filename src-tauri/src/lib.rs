//! ant-browser — Tauri shell, custom `ant://` protocol handler, IPC commands.

pub mod antnet;
pub mod archive;
pub mod cache;
pub mod commands;
pub mod error;
pub mod policy;
pub mod preview;
pub mod protocol;
pub mod settings;
pub mod upload;
pub mod wallet;

use commands::AppCtx;
use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = commands::ctx_data_dir(&app.handle())?;
            std::fs::create_dir_all(&data_dir)?;
            let settings = settings::SettingsStore::load(&data_dir)?;
            let s = settings.get();
            let cache = cache::BlobCache::open(
                data_dir.join("cache"),
                s.cache_max_mb,
                s.cache_ttl_days,
            )?;
            let wallet = Arc::new(wallet::WalletStore::new(&data_dir));
            // Build the backend per-settings. If real-net init fails (no
            // peers configured for Devnet/Custom), fall back to stub and
            // log so the UI still boots.
            let net = match antnet::AntNet::from_settings(&s, &data_dir) {
                Ok(n) => n,
                Err(e) => {
                    tracing::error!("backend init failed, using stub: {e}");
                    antnet::AntNet::stub(data_dir.join("dev-blobs"))
                }
            };

            app.manage(AppCtx {
                net,
                cache,
                wallet,
                settings,
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("ant", |app, request, responder| {
            let uri = request.uri().to_string();
            let app_handle = app.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = app_handle.state::<AppCtx>();
                let ctx = Arc::new(protocol::AntProtoCtx {
                    net:   state.net.clone(),
                    cache: state.cache.clone(),
                });
                let response = protocol::handle(ctx, &uri).await;
                responder.respond(response);
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings_get,
            commands::settings_set,
            commands::cache_stats,
            commands::cache_purge,
            commands::wallet_exists,
            commands::wallet_import,
            commands::wallet_forget,
            commands::upload_preview,
            commands::upload_file,
            commands::upload_dir,
            commands::backend_kind,
            commands::backend_label,
            commands::ping,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ant-browser");
}
