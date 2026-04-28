//! Pre-upload analysis. Walks the picked file/folder, computes upload
//! statistics (sizes, blob count, manifest estimate), and scans every
//! HTML / CSS / JS for **clearnet references** (external `http(s):` URLs)
//! that ant-browser's protocol handler will block at render time.
//!
//! The intent: surface "your fonts/CSS will silently fail at view time"
//! BEFORE the user pays Autonomi to upload the bytes. Because uploads are
//! paid-once and immutable, fixing a missing font means uploading a new
//! site at a new XOR.

use crate::error::{AppError, AppResult};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;
use std::path::{Path, PathBuf};

const INLINE_THRESHOLD: u64 = 4096;

#[derive(Debug, Clone, Serialize)]
pub struct UploadPreview {
    pub kind:                    &'static str, // "file" | "dir"
    pub root_path:               String,
    pub entries:                 Vec<PreviewEntry>,
    pub total_bytes:             u64,
    pub will_link:               usize,
    pub will_inline:             usize,
    pub manifest_size_estimate:  u64,
    pub clearnet_warnings:       Vec<ClearnetWarning>,
    pub render_preview_html:     Option<String>, // single HTML only, sandboxed
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewEntry {
    pub rel_path:    String,
    pub size:        u64,
    pub mime:        String,
    pub will_inline: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClearnetWarning {
    pub file:     String,
    pub kind:     &'static str, // stylesheet | script | image | iframe | font | preconnect | link | meta-refresh | url-import | css-url | js-fetch | other
    pub url:      String,
    pub line:     u32,
    pub severity: &'static str, // "block" (will fail at view time) | "warn" (informational)
}

pub fn analyze(path: &Path) -> AppResult<UploadPreview> {
    if path.is_file() {
        let bytes = std::fs::read(path)?;
        let mime = mime_guess::from_path(path)
            .first_or_octet_stream()
            .essence_str()
            .to_string();
        let warnings = scan_bytes(&bytes, &mime, "(this file)");
        let render_preview = build_render_preview(&bytes, &mime);
        let size = bytes.len() as u64;
        Ok(UploadPreview {
            kind: "file",
            root_path: path.display().to_string(),
            entries: vec![PreviewEntry {
                rel_path: path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                size,
                mime,
                will_inline: false,
            }],
            total_bytes:             size,
            will_link:               1,
            will_inline:             0,
            manifest_size_estimate:  0,
            clearnet_warnings:       warnings,
            render_preview_html:     render_preview,
        })
    } else if path.is_dir() {
        let mut files: Vec<PathBuf> = Vec::new();
        walk_dir(path, &mut files)?;
        if files.is_empty() {
            return Err(AppError::invalid("directory is empty"));
        }

        let mut entries = Vec::with_capacity(files.len());
        let mut warnings = Vec::new();
        let mut total_bytes: u64 = 0;
        let mut manifest_estimate: u64 = 256; // skeleton overhead
        let mut will_link = 0usize;
        let mut will_inline = 0usize;

        // Also build a path → bytes map for the render-preview bundling.
        let mut bytes_by_relpath: std::collections::BTreeMap<String, (Vec<u8>, String)> =
            std::collections::BTreeMap::new();

        for abs in &files {
            let rel = abs
                .strip_prefix(path)
                .map_err(|_| AppError::invalid(format!("strip prefix {}", abs.display())))?;
            let rel_str = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
            let bytes = std::fs::read(abs).map_err(|e| {
                AppError::Other(anyhow::anyhow!(
                    "read {}: {e}",
                    abs.display()
                ))
            })?;
            let size = bytes.len() as u64;
            total_bytes += size;
            let mime = mime_guess::from_path(abs)
                .first_or_octet_stream()
                .essence_str()
                .to_string();

            // Always scan text-ish files for clearnet refs.
            if is_textual_mime(&mime) {
                warnings.extend(scan_bytes(&bytes, &mime, &rel_str));
            }

            let inline = size <= INLINE_THRESHOLD;
            if inline {
                will_inline += 1;
                manifest_estimate += (size * 4 / 3) + 80;
            } else {
                will_link += 1;
                manifest_estimate += rel_str.len() as u64 + 64 + 96;
            }

            entries.push(PreviewEntry {
                rel_path:    rel_str.clone(),
                size,
                mime: mime.clone(),
                will_inline: inline,
            });

            bytes_by_relpath.insert(rel_str, (bytes, mime));
        }

        // Render preview: pick an entry HTML, replace local refs with
        // inline content / data: URLs, wrap with the same strict CSP we use
        // at view time. Skipped silently if no HTML entry can be found.
        let render_preview = pick_entry_html(&entries).and_then(|entry_path| {
            let (entry_bytes, _) = bytes_by_relpath.get(&entry_path)?;
            let html = std::str::from_utf8(entry_bytes).ok()?;
            let bundled = bundle_dir_for_preview(html, &entry_path, &bytes_by_relpath);
            Some(wrap_with_preview_csp(&bundled))
        });

        Ok(UploadPreview {
            kind:                   "dir",
            root_path:              path.display().to_string(),
            entries,
            total_bytes,
            will_link,
            will_inline,
            manifest_size_estimate: manifest_estimate,
            clearnet_warnings:      warnings,
            render_preview_html:    render_preview,
        })
    } else {
        Err(AppError::invalid(format!(
            "not a file or directory: {}",
            path.display()
        )))
    }
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) -> AppResult<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            walk_dir(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

fn is_textual_mime(mime: &str) -> bool {
    matches!(
        mime,
        "text/html"
            | "text/css"
            | "text/plain"
            | "application/javascript"
            | "application/json"
            | "image/svg+xml"
            | "application/xhtml+xml"
            | "application/xml"
            | "text/xml"
    ) || mime.starts_with("text/")
}

fn pick_entry_html(entries: &[PreviewEntry]) -> Option<String> {
    if entries.iter().any(|e| e.rel_path == "/index.html") {
        return Some("/index.html".to_string());
    }
    entries
        .iter()
        .find(|e| e.rel_path.ends_with(".html") || e.rel_path.ends_with(".htm"))
        .map(|e| e.rel_path.clone())
}

/// Build a fully self-contained HTML for the render preview by inlining
/// every referenced same-origin file as a `<style>` / `<script>` block or
/// `data:` URL. Refs we can't resolve (clearnet, missing files) are left
/// as-is — they'll be blocked by the preview's CSP, which mirrors the
/// production protocol-handler CSP.
fn bundle_dir_for_preview(
    html: &str,
    entry_path: &str,
    files: &std::collections::BTreeMap<String, (Vec<u8>, String)>,
) -> String {
    let entry_dir = entry_path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default();

    let mut out = html.to_string();

    // <link rel="stylesheet" href="X"> → <style>...</style>
    let re_link = Regex::new(
        r#"(?is)<link\b[^>]*\brel\s*=\s*["']\s*stylesheet\s*["'][^>]*\bhref\s*=\s*["']([^"']+)["'][^>]*/?>"#,
    )
    .unwrap();
    out = re_link
        .replace_all(&out, |caps: &regex::Captures| {
            let href = &caps[1];
            if is_external_url(href) {
                return caps[0].to_string();
            }
            let target = resolve_rel(&entry_dir, href);
            match files.get(&target) {
                Some((bytes, _)) => match std::str::from_utf8(bytes) {
                    Ok(css) => format!("<style data-inlined-from=\"{}\">\n{}\n</style>", target, css),
                    Err(_) => caps[0].to_string(),
                },
                None => caps[0].to_string(),
            }
        })
        .into_owned();

    // <script src="X"> → <script>...</script>
    let re_script = Regex::new(
        r#"(?is)<script\b[^>]*\bsrc\s*=\s*["']([^"']+)["'][^>]*>\s*</script>"#,
    )
    .unwrap();
    out = re_script
        .replace_all(&out, |caps: &regex::Captures| {
            let src = &caps[1];
            if is_external_url(src) {
                return caps[0].to_string();
            }
            let target = resolve_rel(&entry_dir, src);
            match files.get(&target) {
                Some((bytes, _)) => match std::str::from_utf8(bytes) {
                    Ok(js) => format!("<script data-inlined-from=\"{}\">\n{}\n</script>", target, js),
                    Err(_) => caps[0].to_string(),
                },
                None => caps[0].to_string(),
            }
        })
        .into_owned();

    // <img src="X"> → <img src="data:mime;base64,..."> (binary-safe)
    let re_img = Regex::new(r#"(?is)<img\b([^>]*)\bsrc\s*=\s*["']([^"']+)["']([^>]*)>"#).unwrap();
    out = re_img
        .replace_all(&out, |caps: &regex::Captures| {
            let pre  = &caps[1];
            let src  = &caps[2];
            let post = &caps[3];
            if is_external_url(src) {
                return caps[0].to_string();
            }
            let target = resolve_rel(&entry_dir, src);
            match files.get(&target) {
                Some((bytes, mime)) => {
                    let b64 = B64.encode(bytes);
                    format!(
                        r#"<img{pre} src="data:{mime};base64,{b64}"{post}>"#,
                        pre = pre,
                        post = post
                    )
                }
                None => caps[0].to_string(),
            }
        })
        .into_owned();

    out
}

fn is_external_url(s: &str) -> bool {
    let s = s.trim_start();
    s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("//")
        || s.starts_with("data:")
        || s.starts_with("blob:")
        || s.starts_with("ant:")
        || s.starts_with("ws:")
        || s.starts_with("wss:")
        || s.starts_with("mailto:")
}

fn resolve_rel(base_dir: &str, rel: &str) -> String {
    if rel.starts_with('/') {
        return rel.to_string();
    }
    if base_dir.is_empty() {
        return format!("/{}", rel);
    }
    // crude join: base_dir + '/' + rel, then collapse `./` and `../`.
    let combined = format!("{base_dir}/{rel}");
    let mut parts: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

fn wrap_with_preview_csp(html: &str) -> String {
    let csp = "default-src 'self' data: blob:; \
               script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval' data: blob:; \
               style-src 'self' 'unsafe-inline'; \
               img-src 'self' data: blob:; \
               font-src 'self' data:; \
               media-src 'self' data: blob:; \
               connect-src 'self' data: blob:; \
               frame-src 'self' data: blob:; \
               object-src 'none'; \
               base-uri 'self';";
    let meta = format!(r#"<meta http-equiv="Content-Security-Policy" content="{csp}">"#);
    if let Some(idx) = html.to_ascii_lowercase().find("<head") {
        if let Some(rel_close) = html[idx..].find('>') {
            let after = idx + rel_close + 1;
            let mut out = String::with_capacity(html.len() + meta.len() + 1);
            out.push_str(&html[..after]);
            out.push('\n');
            out.push_str(&meta);
            out.push_str(&html[after..]);
            return out;
        }
    }
    format!("<!doctype html><html><head>{meta}</head><body>{html}</body></html>")
}

// ---------- Render preview (single-HTML) ------------------------------

fn build_render_preview(bytes: &[u8], mime: &str) -> Option<String> {
    if !mime.starts_with("text/html") {
        return None;
    }
    let src = String::from_utf8_lossy(bytes).to_string();
    Some(wrap_with_preview_csp(&src))
}

// ---------- Clearnet detection ----------------------------------------

static RE_HTML_LINK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<link\b[^>]*\bhref\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_SCRIPT_SRC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<script\b[^>]*\bsrc\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_IMG_SRC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<img\b[^>]*\bsrc\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_IFRAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<iframe\b[^>]*\bsrc\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_VIDEO_SRC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<(video|audio|source)\b[^>]*\bsrc\s*=\s*["']\s*(https?:[^"']+)["']"#)
        .unwrap()
});
static RE_HTML_BASE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<base\b[^>]*\bhref\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_META_REFRESH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)<meta\b[^>]*http-equiv\s*=\s*["']\s*refresh\s*["'][^>]*content\s*=\s*["'][^"']*url\s*=\s*(https?:[^"']+)["']"#,
    )
    .unwrap()
});
static RE_HTML_FORM: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<form\b[^>]*\baction\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_A: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)<a\b[^>]*\bhref\s*=\s*["']\s*(https?:[^"']+)["']"#).unwrap()
});
static RE_HTML_PRECONNECT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)<link\b[^>]*\brel\s*=\s*["']\s*(?:preconnect|dns-prefetch|preload|prefetch)\s*["']"#,
    )
    .unwrap()
});
static RE_CSS_IMPORT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)@import\s+(?:url\(\s*)?["']?\s*(https?:[^"')\s]+)"#).unwrap()
});
static RE_CSS_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)url\(\s*["']?\s*(https?:[^"')\s]+)"#).unwrap()
});
static RE_JS_FETCH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)\b(?:fetch|XMLHttpRequest\s*\(\s*\)\s*\.open|new\s+WebSocket|new\s+EventSource)\s*\(\s*["'`]\s*(https?:[^"'`\s]+)"#,
    )
    .unwrap()
});

fn scan_bytes(bytes: &[u8], mime: &str, file_label: &str) -> Vec<ClearnetWarning> {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let line_starts = compute_line_starts(text);

    let scan = |re: &Regex, kind: &'static str, severity: &'static str, group: usize, out: &mut Vec<ClearnetWarning>| {
        for m in re.captures_iter(text) {
            if let Some(url_m) = m.get(group) {
                let url = url_m.as_str().to_string();
                let line = line_of(&line_starts, url_m.start());
                out.push(ClearnetWarning {
                    file: file_label.to_string(),
                    kind,
                    url,
                    line,
                    severity,
                });
            }
        }
    };

    if mime.starts_with("text/html") || mime == "application/xhtml+xml" {
        scan(&RE_HTML_LINK,         "stylesheet/link", "block", 1, &mut out);
        scan(&RE_HTML_SCRIPT_SRC,   "script",          "block", 1, &mut out);
        scan(&RE_HTML_IMG_SRC,      "image",           "block", 1, &mut out);
        scan(&RE_HTML_IFRAME,       "iframe",          "block", 1, &mut out);
        scan(&RE_HTML_VIDEO_SRC,    "media",           "block", 2, &mut out);
        scan(&RE_HTML_BASE,         "base-href",       "block", 1, &mut out);
        scan(&RE_HTML_META_REFRESH, "meta-refresh",    "block", 1, &mut out);
        scan(&RE_HTML_FORM,         "form-action",     "block", 1, &mut out);
        scan(&RE_HTML_A,            "anchor-href",     "warn",  1, &mut out);
        // Style/script tag *contents*: scan inline styles & inline scripts too.
        scan(&RE_CSS_IMPORT, "css-@import", "block", 1, &mut out);
        scan(&RE_CSS_URL,    "css-url()",   "block", 1, &mut out);
        scan(&RE_JS_FETCH,   "js-fetch",    "block", 1, &mut out);
        // preconnect/preload pointing at clearnet — informational.
        for m in RE_HTML_PRECONNECT.captures_iter(text) {
            if let Some(_full) = m.get(0) {
                // We don't have the URL here (would need a second capture);
                // emit a generic note keyed to the line.
                let line = line_of(&line_starts, m.get(0).unwrap().start());
                // Try to extract the href from the same tag.
                let tag = m.get(0).unwrap().as_str();
                if let Some(c) = Regex::new(r#"(?i)href\s*=\s*["']\s*(https?:[^"']+)["']"#)
                    .unwrap()
                    .captures(tag)
                {
                    out.push(ClearnetWarning {
                        file:     file_label.to_string(),
                        kind:     "preconnect/preload",
                        url:      c.get(1).unwrap().as_str().to_string(),
                        line,
                        severity: "warn",
                    });
                }
            }
        }
    } else if mime == "text/css" {
        scan(&RE_CSS_IMPORT, "css-@import", "block", 1, &mut out);
        scan(&RE_CSS_URL,    "css-url()",   "block", 1, &mut out);
    } else if mime == "application/javascript" || mime.starts_with("text/javascript") {
        scan(&RE_JS_FETCH, "js-fetch", "block", 1, &mut out);
    } else if mime == "image/svg+xml" {
        // SVGs can embed <image href=...>, <use href=...>, etc.
        let re = Regex::new(r#"(?i)\b(?:href|xlink:href)\s*=\s*["']\s*(https?:[^"']+)["']"#)
            .unwrap();
        scan(&re, "svg-href", "block", 1, &mut out);
    }

    // Final dedup: same (kind, url, line) appearing multiple times → keep one.
    out.sort_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then(a.kind.cmp(b.kind))
            .then(a.url.cmp(&b.url))
    });
    out.dedup_by(|a, b| a.kind == b.kind && a.url == b.url && a.line == b.line);
    out
}

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut v = vec![0usize];
    for (i, c) in text.char_indices() {
        if c == '\n' {
            v.push(i + 1);
        }
    }
    v
}

fn line_of(starts: &[usize], offset: usize) -> u32 {
    let idx = starts.partition_point(|&s| s <= offset);
    idx.max(1) as u32
}

// Force `B64` usage (silence dead-code warning until we reuse it).
#[allow(dead_code)]
fn _b64_keep(b: &[u8]) -> String {
    B64.encode(b)
}
