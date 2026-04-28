//! Upload helpers: single file → blob; directory → manifest + per-file blobs.

use crate::antnet::AntNet;
use crate::archive::{Manifest, ManifestEntry, MIME_MANIFEST};
use crate::error::{xor_to_hex, AppError, AppResult};
use std::path::{Path, PathBuf};

const INLINE_THRESHOLD: u64 = 4096;

#[derive(Debug, Clone, serde::Serialize)]
pub struct UploadResult {
    /// `ant://<xor-hex>` — XOR is the URL host, so relative refs in HTML
    /// (`<link href="x.css">`) resolve back into the same XOR.
    pub url:        String,
    /// 64-char lowercase hex.
    pub xor:        String,
    /// "single-file" or "site-manifest"
    pub kind:       &'static str,
    /// Number of blobs uploaded (1 for single-file, N+1 for site).
    pub blob_count: usize,
    /// Total bytes uploaded.
    pub total_bytes: u64,
}

pub async fn upload_file(
    net: &AntNet,
    secret_hex: &str,
    path: &Path,
) -> AppResult<UploadResult> {
    let bytes = std::fs::read(path)?;
    let total = bytes.len() as u64;
    let xor = net.upload_blob(bytes, secret_hex).await?;
    Ok(UploadResult {
        url:         format!("ant://{}", xor_to_hex(&xor)),
        xor:         xor_to_hex(&xor),
        kind:        "single-file",
        blob_count:  1,
        total_bytes: total,
    })
}

pub async fn upload_dir(
    net: &AntNet,
    secret_hex: &str,
    dir: &Path,
) -> AppResult<UploadResult> {
    if !dir.is_dir() {
        return Err(AppError::invalid(format!(
            "not a directory: {}",
            dir.display()
        )));
    }

    let mut files: Vec<PathBuf> = Vec::new();
    walk_dir(dir, &mut files)?;
    if files.is_empty() {
        return Err(AppError::invalid("directory is empty"));
    }

    let mut manifest = Manifest::new("/index.html");
    let mut total_bytes: u64 = 0;
    let mut blob_count: usize = 0;

    for abs in &files {
        let rel = abs
            .strip_prefix(dir)
            .map_err(|_| AppError::invalid(format!("path strip: {}", abs.display())))?;
        let rel_str = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
        let mime = mime_guess::from_path(abs)
            .first_or_octet_stream()
            .essence_str()
            .to_string();

        let bytes = std::fs::read(abs)?;
        let len = bytes.len() as u64;
        total_bytes += len;

        let entry = if len <= INLINE_THRESHOLD {
            ManifestEntry::Inline {
                inline: base64_encode(&bytes),
                mime:   Some(mime),
            }
        } else {
            blob_count += 1;
            let xor = net.upload_blob(bytes, secret_hex).await?;
            ManifestEntry::Linked {
                xor:  xor_to_hex(&xor),
                mime: Some(mime),
            }
        };
        manifest.files.insert(rel_str, entry);
    }

    // Pick the entry: prefer /index.html, else first .html, else first file.
    let entry = pick_entry(&manifest);
    manifest.entry = entry;

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| AppError::manifest(format!("encode: {e}")))?;
    let manifest_len = manifest_json.len() as u64;
    let root_xor = net.upload_blob(manifest_json, secret_hex).await?;
    blob_count += 1;
    total_bytes += manifest_len;

    Ok(UploadResult {
        url:         format!("ant://{}", xor_to_hex(&root_xor)),
        xor:         xor_to_hex(&root_xor),
        kind:        "site-manifest",
        blob_count,
        total_bytes,
    })
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) -> AppResult<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            walk_dir(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn pick_entry(m: &Manifest) -> String {
    if m.files.contains_key("/index.html") {
        return "/index.html".into();
    }
    if let Some(html) = m.files.keys().find(|k| k.ends_with(".html")) {
        return html.clone();
    }
    if let Some(first) = m.files.keys().next() {
        return first.clone();
    }
    "/".into()
}

// minimal base64 encoder (RFC 4648, with padding) — kept dep-free.
fn base64_encode(data: &[u8]) -> String {
    const CHARS: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(CHARS[(b0 >> 2) as usize] as char);
        out.push(CHARS[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(CHARS[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARS[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

// Re-export so commands.rs can refer to it from the manifest constant.
#[allow(dead_code)]
pub const MANIFEST_MIME: &str = MIME_MANIFEST;
