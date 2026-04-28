//! Request-policy decisions for the WebView. Gates non-`ant:` schemes behind
//! the user-controlled "unsafe clearnet" setting (default: OFF).

use crate::settings::SettingsStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Block,
    /// Permitted only because the user enabled `unsafe_clearnet`.
    AllowUnsafe,
}

pub fn classify(uri: &str, settings: &SettingsStore) -> Decision {
    let lower = uri.to_ascii_lowercase();

    // ant: and tauri-internal schemes always pass.
    if lower.starts_with("ant:")
        || lower.starts_with("tauri:")
        || lower.starts_with("ipc:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("about:")
        || lower.starts_with("asset:")
    {
        return Decision::Allow;
    }

    // Non-ant: schemes only with explicit opt-in.
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ws://")
        || lower.starts_with("wss://")
    {
        if settings.unsafe_clearnet() {
            return Decision::AllowUnsafe;
        }
        return Decision::Block;
    }

    Decision::Block
}

pub fn safe_csp_for_ant() -> &'static str {
    // Strict CSP attached to every served ant:// document. `'unsafe-inline'`
    // for style is a pragmatic concession for static SPAs; tighten in v0.2.
    concat!(
        "default-src 'self' ant: data: blob:; ",
        "script-src 'self' ant: 'wasm-unsafe-eval' 'unsafe-inline'; ",
        "connect-src 'self' ant:; ",
        "img-src 'self' ant: data: blob:; ",
        "style-src 'self' ant: 'unsafe-inline'; ",
        "font-src 'self' ant: data:; ",
        "media-src 'self' ant: data: blob:; ",
        "frame-src 'self' ant:; ",
        "object-src 'none'; ",
        "base-uri 'self'; ",
        "form-action 'self' ant:"
    )
}
