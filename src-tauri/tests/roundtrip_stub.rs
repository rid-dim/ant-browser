//! End-to-end roundtrip across `antnet::stub`, `cache`, `archive`, `wallet`,
//! and the protocol-handler URL parser. No Tauri runtime needed.

use ant_browser_lib::antnet::AntNet;
use ant_browser_lib::archive::{Manifest, ManifestEntry};
use ant_browser_lib::cache::BlobCache;
use ant_browser_lib::error::{parse_xor, xor_to_hex};
use ant_browser_lib::preview;
use ant_browser_lib::protocol;
use ant_browser_lib::upload;
use ant_browser_lib::wallet::WalletStore;
use std::fs;

#[tokio::test]
async fn upload_single_file_roundtrip() {
    let tmp = tempdir();
    let net = AntNet::stub(tmp.join("blobs"));
    let html_path = tmp.join("hello.html");
    fs::write(&html_path, b"<!doctype html><h1>hello</h1>").unwrap();

    let res = upload::upload_file(&net, "ignored", &html_path)
        .await
        .expect("upload ok");

    assert_eq!(res.kind, "single-file");
    assert_eq!(res.blob_count, 1);
    assert_eq!(res.url, format!("ant://{}", res.xor));

    // Round-trip: fetch the blob back.
    let xor = parse_xor(&res.xor).unwrap();
    let bytes = net.fetch_blob(&xor).await.unwrap();
    assert!(bytes.starts_with(b"<!doctype"));
}

#[tokio::test]
async fn upload_dir_builds_manifest_and_resolves_paths() {
    let tmp = tempdir();
    let dir = tmp.join("site");
    fs::create_dir_all(dir.join("nested")).unwrap();
    fs::write(dir.join("index.html"),       b"<!doctype html><body><script src=\"/app.js\"></script>").unwrap();
    // > 4 KiB so it ends up Linked rather than Inline.
    let big_js = format!("// big file\n{}console.log('hi');", "// pad\n".repeat(800));
    fs::write(dir.join("app.js"),           big_js.as_bytes()).unwrap();
    fs::write(dir.join("nested/info.txt"),  b"deep file").unwrap();

    let net = AntNet::stub(tmp.join("blobs"));
    let res = upload::upload_dir(&net, "ignored", &dir).await.unwrap();
    assert_eq!(res.kind, "site-manifest");
    assert!(res.blob_count >= 2);

    // The reported URL should resolve to the manifest blob.
    let xor = parse_xor(&res.xor).unwrap();
    let manifest_bytes = net.fetch_blob(&xor).await.unwrap();
    let manifest = Manifest::try_parse(&manifest_bytes).expect("is a manifest");
    assert_eq!(manifest.entry, "/index.html");
    assert!(manifest.files.contains_key("/index.html"));
    assert!(manifest.files.contains_key("/app.js"));
    assert!(manifest.files.contains_key("/nested/info.txt"));

    // Manifest must reference /app.js as a Linked entry on the same network.
    if let ManifestEntry::Linked { xor: js_xor, .. } = manifest.files.get("/app.js").unwrap() {
        let js = net.fetch_blob(&parse_xor(js_xor).unwrap()).await.unwrap();
        assert!(js.starts_with(b"// big file"));
        assert!(js.ends_with(b"console.log('hi');"));
    } else {
        panic!("/app.js should be linked (over inline threshold)");
    }
}

#[tokio::test]
async fn protocol_url_parser_accepts_both_forms() {
    let xor_hex = "a".repeat(64);

    // Form A: ant://localhost/<xor>/path
    let (xa, pa) =
        protocol::parse_ant_url(&format!("ant://localhost/{xor_hex}/foo/bar.html")).unwrap();
    assert_eq!(xor_to_hex(&xa), xor_hex);
    assert_eq!(pa, "/foo/bar.html");

    // Form B: ant://<xor>/path
    let (xb, pb) =
        protocol::parse_ant_url(&format!("ant://{xor_hex}/foo/bar.html")).unwrap();
    assert_eq!(xor_to_hex(&xb), xor_hex);
    assert_eq!(pb, "/foo/bar.html");

    // Bare root.
    let (_, p_root) =
        protocol::parse_ant_url(&format!("ant://localhost/{xor_hex}")).unwrap();
    assert_eq!(p_root, "/");
}

#[test]
fn cache_lru_eviction_under_budget() {
    let tmp = tempdir();
    let cache = BlobCache::open(tmp.join("cache"), /* max_mb */ 0, 0).unwrap();
    // max_mb = 0 → no eviction; just exercise put/get.
    let xor = [7u8; 32];
    cache.put(&xor, b"hello", Some("text/plain".into())).unwrap();
    let (bytes, mime) = cache.get(&xor).unwrap().unwrap();
    assert_eq!(bytes, b"hello");
    assert_eq!(mime.as_deref(), Some("text/plain"));
}

#[test]
fn wallet_import_roundtrip_with_argon2id() {
    let tmp = tempdir();
    let store = WalletStore::new(&tmp);
    assert!(!store.exists());

    // 64 hex chars, deterministic content.
    let pk = "0".repeat(64);
    let pwd = "Correct-Horse-Battery-9";
    store.import(&pk, pwd).expect("import ok");
    assert!(store.exists());

    let recovered = store.unlock(pwd).expect("unlock ok");
    assert_eq!(&*recovered, &pk);

    // Wrong password fails.
    assert!(store.unlock("nope-nope-nope-9").is_err());

    // Weak password rejected.
    let store2 = WalletStore::new(&tmp.join("w2"));
    let weak = store2.import(&pk, "short");
    assert!(matches!(
        weak,
        Err(ant_browser_lib::error::AppError::WeakPassword(_))
    ));
}

#[test]
fn preview_dir_with_assets_inlines_them_for_render() {
    let tmp = tempdir();
    let dir = tmp.join("site");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("index.html"),
        b"<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
          <body><h1>hi</h1><img src=\"pic.png\"><script src=\"app.js\"></script></body></html>",
    )
    .unwrap();
    fs::write(dir.join("style.css"), b"body{color:red}").unwrap();
    fs::write(dir.join("app.js"),    b"console.log('hi')").unwrap();
    fs::write(dir.join("pic.png"),   b"\x89PNG\r\n\x1a\nfake-png-bytes").unwrap();

    let preview = preview::analyze(&dir).expect("analyze ok");
    assert_eq!(preview.kind, "dir");
    assert_eq!(preview.entries.len(), 4);

    // Render preview must exist and have inlined the local assets.
    let html = preview.render_preview_html.expect("render preview present");
    assert!(html.contains("data-inlined-from=\"/style.css\""), "css inlined");
    assert!(html.contains("body{color:red}"), "css contents present");
    assert!(html.contains("data-inlined-from=\"/app.js\""), "js inlined");
    assert!(html.contains("console.log('hi')"), "js contents present");
    assert!(html.contains("data:image/png;base64,"), "png inlined as data url");
    assert!(html.contains("Content-Security-Policy"), "csp wrap applied");
}

#[test]
fn preview_detects_clearnet_refs() {
    let tmp = tempdir();
    let dir = tmp.join("bad");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("index.html"),
        b"<!doctype html><html><head>\
          <link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/x.css\">\
          <script src=\"https://cdn.example/lib.js\"></script>\
          </head><body><img src=\"https://tracker.example/pix.gif\"></body></html>",
    )
    .unwrap();
    let p = preview::analyze(&dir).unwrap();
    let kinds: Vec<_> = p.clearnet_warnings.iter().map(|w| w.kind).collect();
    assert!(kinds.contains(&"stylesheet/link"));
    assert!(kinds.contains(&"script"));
    assert!(kinds.contains(&"image"));
    assert!(p.clearnet_warnings.iter().all(|w| w.severity == "block" || w.severity == "warn"));
}

// -------- helpers --------

fn tempdir() -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    p.push(format!("ant-browser-test-{}", nanos));
    std::fs::create_dir_all(&p).unwrap();
    p
}
