//! `ant://` URI scheme protocol handler. Resolves an XOR address (with
//! optional sub-path) to bytes via the cache + antnet pipeline, then serves
//! the bytes back to the WebView with a strict CSP and a sane Content-Type.

use crate::antnet::AntNet;
use crate::archive::{Manifest, ManifestEntry};
use crate::cache::BlobCache;
use crate::error::{parse_xor, AppError, AppResult};
use crate::policy::safe_csp_for_ant;
use std::sync::Arc;
use tauri::http::{header, Response, StatusCode};

#[derive(Clone)]
pub struct AntProtoCtx {
    pub net:   AntNet,
    pub cache: BlobCache,
}

/// Canonical form: `ant://<xor-hex>[/sub/path]` — XOR is the URL host,
/// which keeps relative-URL resolution inside the same site (`style.css`
/// from base `ant://<xor>/index.html` resolves to `ant://<xor>/style.css`).
///
/// We also accept the legacy `ant://localhost/<xor-hex>[/sub/path]` form
/// (used in earlier dev builds and in some tests) — if the URL host is
/// `localhost` or empty and the first path segment looks like a 64-char
/// hex string, we treat it as the XOR. Either way, the chrome's address
/// bar canonicalizes user input to the bare form before navigating.
pub fn parse_ant_url(uri: &str) -> AppResult<([u8; 32], String)> {
    let parsed = url::Url::parse(uri)
        .map_err(|e| AppError::invalid(format!("parse {uri}: {e}")))?;
    if parsed.scheme() != "ant" {
        return Err(AppError::invalid(format!("not ant://: {uri}")));
    }

    let host = parsed.host_str().unwrap_or("").to_string();
    let path = parsed.path().to_string();
    let segments: Vec<&str> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    // Variant A: ant://localhost/<xor>[/rest]
    if host == "localhost" || host.is_empty() {
        let first = segments.first().copied().unwrap_or("");
        let xor = parse_xor(first)?;
        let rest = if segments.len() > 1 {
            format!("/{}", segments[1..].join("/"))
        } else {
            "/".to_string()
        };
        return Ok((xor, rest));
    }

    // Variant B: ant://<xor>[/rest]
    let xor = parse_xor(&host)?;
    let rest = if segments.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", segments.join("/"))
    };
    Ok((xor, rest))
}

pub async fn handle(
    ctx: Arc<AntProtoCtx>,
    uri: &str,
) -> Response<Vec<u8>> {
    match resolve(ctx, uri).await {
        Ok((bytes, mime)) => {
            let mut b = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header("Content-Security-Policy", safe_csp_for_ant())
                .header("X-Content-Type-Options", "nosniff")
                .header("Referrer-Policy", "no-referrer")
                .header(
                    "Permissions-Policy",
                    "camera=(), microphone=(), geolocation=(), payment=()",
                )
                .header("Access-Control-Allow-Origin", "*")
                .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable");
            // Ensure custom protocol responses include a Vary header so
            // sub-resource requests don't get squashed across origins.
            b = b.header("Vary", "Origin");
            b.body(bytes).expect("response builds")
        }
        Err(e) => {
            let msg = e.to_string();
            Response::builder()
                .status(match &e {
                    AppError::NotFound(_) => StatusCode::NOT_FOUND,
                    AppError::InvalidUri(_) => StatusCode::BAD_REQUEST,
                    AppError::Unauthorized(_) => StatusCode::FORBIDDEN,
                    _ => StatusCode::INTERNAL_SERVER_ERROR,
                })
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header("Content-Security-Policy", safe_csp_for_ant())
                .body(msg.into_bytes())
                .expect("err response builds")
        }
    }
}

async fn resolve(ctx: Arc<AntProtoCtx>, uri: &str) -> AppResult<(Vec<u8>, String)> {
    let (root_xor, sub_path) = parse_ant_url(uri)?;
    let (root_bytes, root_mime) = fetch_with_cache(&ctx, &root_xor).await?;

    // If the root blob is a manifest, dispatch through it.
    if let Some(manifest) = Manifest::try_parse(&root_bytes) {
        let entry = manifest.lookup(&sub_path)?;
        let (mut bytes, mime) = resolve_entry(&ctx, entry, &sub_path, &manifest).await?;
        // Belt-and-suspenders: even though we normalize URLs to `ant://<xor>/`
        // in the chrome, an HTML page that the user opens via a bare
        // `ant://<xor>` URL otherwise computes relative URLs against the
        // empty path, which on some WebView impls drops the host. Forcing
        // `<base href="ant://<xor>/">` keeps every `<link href="x.css">`,
        // `<script src="y.js">`, `<img src="z.png">` inside this XOR.
        if mime.starts_with("text/html") {
            bytes = inject_base_href(&bytes, &root_xor);
        }
        return Ok((bytes, mime));
    }

    // Otherwise: serve the single blob, regardless of sub_path.
    let mime = root_mime.unwrap_or_else(|| guess_single_blob_mime(&root_bytes));
    let bytes = if mime.starts_with("text/html") {
        inject_base_href(&root_bytes, &root_xor)
    } else {
        root_bytes
    };
    Ok((bytes, mime))
}

fn inject_base_href(html: &[u8], root_xor: &[u8; 32]) -> Vec<u8> {
    let s = match std::str::from_utf8(html) {
        Ok(s) => s,
        Err(_) => return html.to_vec(), // not text — leave alone
    };
    let lower = s.to_ascii_lowercase();
    // If the page already declares a <base> tag, respect it.
    if lower.contains("<base ") || lower.contains("<base>") {
        return html.to_vec();
    }
    let base_tag = format!(
        r#"<base href="ant://{xor}/">"#,
        xor = crate::error::xor_to_hex(root_xor)
    );
    // Insert right after the opening <head ...> tag if present, else just
    // prepend the tag to the document.
    if let Some(idx) = lower.find("<head") {
        // Find the end of the opening tag
        if let Some(rel_close) = s[idx..].find('>') {
            let after = idx + rel_close + 1;
            let mut out = String::with_capacity(s.len() + base_tag.len() + 1);
            out.push_str(&s[..after]);
            out.push('\n');
            out.push_str(&base_tag);
            out.push_str(&s[after..]);
            return out.into_bytes();
        }
    }
    // No <head> — synthesize one so the base tag has effect.
    format!(
        "<!doctype html><html><head>{base_tag}</head><body>{s}</body></html>",
    )
    .into_bytes()
}

async fn resolve_entry(
    ctx: &AntProtoCtx,
    entry: &ManifestEntry,
    path: &str,
    _manifest: &Manifest,
) -> AppResult<(Vec<u8>, String)> {
    match entry {
        ManifestEntry::Linked { xor, mime } => {
            let xor = parse_xor(xor)?;
            let (bytes, _) = fetch_with_cache(ctx, &xor).await?;
            let m = mime
                .clone()
                .unwrap_or_else(|| Manifest::mime_of(entry, path));
            Ok((bytes, m))
        }
        ManifestEntry::Inline { inline, mime } => {
            let bytes = base64_decode(inline)
                .ok_or_else(|| AppError::manifest("bad base64 in inline entry"))?;
            let m = mime
                .clone()
                .unwrap_or_else(|| Manifest::mime_of(entry, path));
            Ok((bytes, m))
        }
        ManifestEntry::Redirect { redirect } => Err(AppError::invalid(format!(
            "redirect not yet implemented (target {redirect})"
        ))),
    }
}

async fn fetch_with_cache(
    ctx: &AntProtoCtx,
    xor: &[u8; 32],
) -> AppResult<(Vec<u8>, Option<String>)> {
    if let Some(hit) = ctx.cache.get(xor)? {
        return Ok(hit);
    }
    let bytes = ctx.net.fetch_blob(xor).await?;
    let mime = sniff_mime(&bytes);
    ctx.cache.put(xor, &bytes, mime.clone())?;
    Ok((bytes, mime))
}

fn guess_single_blob_mime(bytes: &[u8]) -> String {
    // Quick heuristic: HTML if the first non-ws byte starts with `<`.
    let head = bytes.iter().take(64).copied().collect::<Vec<u8>>();
    let trimmed = head
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &head[i..])
        .unwrap_or(&head);
    if trimmed.starts_with(b"<!DOCTYPE")
        || trimmed.starts_with(b"<!doctype")
        || trimmed.starts_with(b"<html")
        || trimmed.starts_with(b"<HTML")
    {
        return "text/html; charset=utf-8".to_string();
    }
    if trimmed.starts_with(b"{") || trimmed.starts_with(b"[") {
        return "application/json".to_string();
    }
    "application/octet-stream".to_string()
}

fn sniff_mime(bytes: &[u8]) -> Option<String> {
    Some(guess_single_blob_mime(bytes))
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    // Tiny self-contained base64 decoder so we don't pull a dep just for this.
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let cleaned: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if cleaned.is_empty() {
        return Some(Vec::new());
    }
    let mut lookup = [0xFFu8; 256];
    for (i, &b) in CHARS.iter().enumerate() {
        lookup[b as usize] = i as u8;
    }
    let mut input: Vec<u8> = cleaned.into_iter().take_while(|c| *c != b'=').collect();
    while input.len() % 4 != 0 {
        input.push(b'A');
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    for chunk in input.chunks(4) {
        let v: [u8; 4] = [
            lookup[chunk[0] as usize],
            lookup[chunk[1] as usize],
            lookup[chunk[2] as usize],
            lookup[chunk[3] as usize],
        ];
        if v.iter().any(|x| *x == 0xFF) {
            return None;
        }
        let n = (u32::from(v[0]) << 18)
            | (u32::from(v[1]) << 12)
            | (u32::from(v[2]) << 6)
            | u32::from(v[3]);
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
    }
    // Trim padding artifacts based on `=` count in the original input.
    let pad = s.bytes().filter(|c| *c == b'=').count();
    out.truncate(out.len().saturating_sub(pad));
    Some(out)
}
