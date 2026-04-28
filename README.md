# ant-browser

A Tauri 2 browser for the [Autonomi 2.0](https://autonomi.com) network.

---

> # ⚠ EXPERIMENTAL RESEARCH PROJECT — USE AT YOUR OWN RISK
>
> **ant-browser is a v0.1 research prototype. It has not been audited.
> It almost certainly contains serious security bugs. The technology it
> sits on top of is itself research-grade and inherently unsafe to point
> at untrusted data.**
>
> ## What you are accepting if you run this software
>
> - **Arbitrary code execution from strangers.** An `ant://` URL is a
>   pointer to opaque bytes on a public, permissionless P2P network.
>   Anyone can publish anything there. When you open such a URL, the
>   browser fetches those bytes, possibly decrypts them, *assembles them
>   on your machine*, and renders/executes them inside a WebView. There
>   is **no way to know in advance** whether the content is benign,
>   malicious, illegal in your jurisdiction, or specifically crafted to
>   exploit a bug in your platform's WebView, your OS, or this browser.
>
> - **No safe preview.** Self-encrypted chunks are opaque ciphertext on
>   the wire. The decision whether the resulting plaintext is dangerous
>   can only be made *after* you have already decrypted and (partially)
>   assembled it locally. There is no honest signal you can rely on
>   before that step.
>
> - **No moderation, no takedowns, no redress.** Autonomi data is
>   paid-once and perpetual. Once content exists at an XOR address, it
>   cannot be deleted, recalled, edited, or unpublished — by you or by
>   anyone else. If you upload something you regret, that something is
>   public forever.
>
> - **Unknown attack surface.** The dependency tree spans pre-release
>   crates, an embedded WebView, custom URI scheme handlers, EVM RPC,
>   experimental post-quantum primitives, and the alpha-quality
>   `ant-core` library. Each layer has plausible bugs that we have not
>   audited and probably cannot enumerate. The *combinations* are even
>   less understood.
>
> - **Wallet & key risk.** If you import an EVM private key:
>   - the encryption-at-rest scheme (Argon2id + ChaCha20-Poly1305) is
>     conventional but the surrounding code is unaudited;
>   - decrypting a key requires running this binary, which is itself
>     unaudited;
>   - any successful exploit of the WebView, the protocol handler, or
>     the Tauri IPC boundary can plausibly reach your wallet;
>   - upload is paid in ANT and ETH on Arbitrum One — bugs can result
>     in real, irrecoverable financial loss.
>
> - **Privacy.** P2P networks leak metadata. Every `ant://` fetch
>   reveals to the network that *somebody* requested that XOR. The
>   "unsafe clearnet" toggle, if you ever enable it, additionally lets
>   pages talk to arbitrary HTTP(S) endpoints.
>
> ## Recommended posture
>
> - Run this **only on a throwaway machine, in a VM, or in a sandbox**
>   you don't mind reinstalling.
> - Use **disposable wallets** funded with the minimum necessary ANT/ETH
>   for whatever experiment you're running. Never import a wallet that
>   holds anything you'd miss.
> - Never open `ant://` URLs from people you don't trust. Treat every
>   unknown XOR as hostile by default.
> - Keep "unsafe clearnet content" **off**. It's there for debugging,
>   not for normal use.
> - Watch the project until v1.0 (or fork) before assuming any of this
>   is stable, secure, or honest about what it does.
>
> The author offers **no warranty**. By running this software you accept
> that any data loss, data leak, financial loss, malware infection, or
> legal exposure you incur is **entirely your problem**.

---

> **Status:** experimental, v0.1. Default build connects to **Autonomi 2.0
> mainnet** on Arbitrum One with a built-in bootstrap-peer list (sourced
> from `ant-cli`'s `bootstrap_peers.toml`, mirrored from `ant-git`).
> An offline FS-backed stub is available behind
> `--no-default-features --features antnet-stub-only` for UI / protocol
> work without paying ANT or burning gas.

## What it does

- **Address bar** accepts `ant://<xor-hex>[/path]` URLs (XOR is the URL
  *host*, **not** a path segment — that matters for relative-URL
  resolution in multi-file sites). Bare `<xor>` and the legacy
  `ant://localhost/<xor>` form are auto-canonicalized to `ant://<xor>/`.
- **Single-HTML SPAs and multi-file static sites** both supported. Multi-
  file sites use a JSON site manifest (`ant-site/1`); see
  `src-tauri/src/archive.rs`. The protocol handler injects a
  `<base href="ant://<xor>/">` into served HTML so embedded
  `<link>` / `<script>` / `<img>` refs always resolve back into the
  same XOR.
- **Pre-upload preview**. Pick a folder or HTML; the app analyzes it
  before any bytes leave your machine:
  - file tree with sizes, MIMEs, and inline-vs-linked classification;
  - **clearnet warnings** — every external `<link>`, `<script>`,
    `<img>`, `<iframe>`, `<form>`, `@import`, CSS `url()`, JS `fetch`
    etc. is flagged with file path, line number, and severity. These
    will be silently blocked at view time; uploads are paid-once and
    immutable, so you fix them locally first.
  - **render preview iframe** — local refs are inlined as
    `<style>` / `<script>` / `data:` URLs, wrapped in the same strict
    CSP the protocol handler uses, so what you see is what visitors
    will see.
- **Strict CSP per response**: blocks all clearnet schemes by default.
- **Unsafe clearnet** toggle (Settings) flips on a red pulsing border
  around the window when active. Off by default; never persisted between
  app starts without explicit confirm.
- **Wallet keystore**: import an EVM private key, encrypted at rest with
  Argon2id + ChaCha20-Poly1305 using a user password (≥ 12 chars,
  ≥ 3 character classes). Decrypted ephemerally for upload, then
  zeroized.
- **Upload** of a single file or a folder (builds the manifest, uploads
  each blob > 4 KiB, inlines smaller files into the manifest, uploads
  the manifest itself).
- **Blob cache** with size budget + optional TTL (LRU eviction). Default
  500 MB, no TTL.
- **Back / forward navigation** with a custom history stack: works for
  iframe link clicks, not just chrome-level navigations.

## Quickstart

### Preconditions

| | requirement |
|---|---|
| **Rust** | `rustup` with stable toolchain ≥ **1.91** (`rustup update stable`) |
| **Linux deps** | `libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev pkg-config build-essential` |
| **macOS** | Xcode Command Line Tools |
| **Windows** | WebView2 runtime (Tauri auto-installs on first run); MSVC build tools |
| **Wallet** *(only for upload)* | a throwaway EVM wallet on Arbitrum One with a small amount of ETH (gas) and ANT (storage) |

### Get the code

```bash
git clone https://github.com/rid-dim/ant-browser
cd ant-browser
```

### Linux dependencies (one-time)

```bash
sudo apt update && sudo apt install -y \
  libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
  libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev \
  libssl-dev pkg-config build-essential curl wget file
```

### Run (real Autonomi mainnet — default)

```bash
cargo run --release --bin ant-browser
```

The first build downloads and compiles the full ant-core dependency tree
(saorsa-pqc, alloy, evmlib, self_encryption, …) — expect **5–15 minutes
on a fast machine, longer on a laptop**. Subsequent runs are quick.

### Run (offline dev mode — no network, no wallet, no cost)

```bash
cargo run --release --no-default-features --features antnet-stub-only \
          --bin ant-browser
```

Then in the app go to ⚙ Settings → Backend → "Dev stub · no network" and
restart. `ant://<xor>` URLs in stub mode resolve against an FS-backed
mock under your OS app-data dir (so you can exercise the upload pipeline
and the render preview without spending ANT).

### First publish (mainnet)

1. ⚙ Settings → "Import private key…" — paste a 64-hex EVM key, set a
   password (≥ 12 chars, ≥ 3 of {lower, upper, digit, symbol}).
2. ↑ Upload → "Pick folder…" → pick `examples/manga-site/` (or your own
   static SPA / single `.html`).
3. Review the **upload preview** — confirm there are no clearnet
   warnings (red items in the preview list mean the resource will be
   blocked at view time, so fix those *before* paying to upload).
4. Type the wallet password → Upload. The first upload also calls
   `approve_token_spend` on Arbitrum One; expect a couple of seconds
   of on-chain settling.
5. The result panel shows your `ant://<xor>` URL. Copy it, share it, or
   click "Open it now".

### Examples shipped in `examples/`

| path | what it is | how to upload |
|---|---|---|
| `examples/manga.html` | A single self-contained HTML with a 4 MB manga PNG inlined as base64. Demonstrates the single-blob path. | ↑ Upload → "Pick file…" |
| `examples/manga-site/` | Same content but as a multi-file static site (`index.html`, `style.css`, `app.js`, `manga.png`). Demonstrates the multi-file manifest + recursive `ant://` resolution path. | ↑ Upload → "Pick folder…" |
| `examples/sample-site/` | Tiny diagnostic page that prints its current `ant://` URL, exercises `localStorage`, and tries (and expects to fail) one clearnet fetch. | ↑ Upload → "Pick folder…" |

The first time you upload either of the above on mainnet, expect a few
seconds of on-chain settling for `approve_token_spend`. After that,
re-uploads are quick.

### Optional: Tauri CLI for bundling installers

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri build         # produces .deb / .AppImage / .dmg / .msi as appropriate
```

App icons in `src-tauri/icons/` are procedurally generated ant
silhouettes (see `scripts/make_icons.py`). They look fine; swap in
proper artwork before shipping installers if you want.

---

## Build matrix

| invocation | backend | network access | wallet needed |
|---|---|---|---|
| `cargo run --release` | real ant-core, mainnet default | yes | for upload |
| `cargo run --release --no-default-features --features antnet-stub-only` | FS stub | no | no |
| `cargo run --release` (and pick "Dev stub" in ⚙) | FS stub | no | no |
| `cargo run --release` (and pick "Devnet" in ⚙) | real ant-core, loopback peers | yes | for upload |

## Project layout

```
ant-browser/
├── CONCEPT.md                 # design notes
├── HANDOFF.md                 # session-state snapshot for next dev
├── Cargo.toml                 # workspace + release profile
├── Cargo.lock                 # committed (binary crate)
├── src-tauri/                 # Rust backend
│   ├── Cargo.toml
│   ├── build.rs
│   ├── tauri.conf.json
│   ├── capabilities/
│   │   └── default.json       # IPC permission allow-list
│   ├── icons/                 # ant icons (regen: scripts/make_icons.py)
│   ├── src/
│   │   ├── main.rs            # entry → lib::run()
│   │   ├── lib.rs             # Tauri builder, plugins, ant://-protocol
│   │   ├── error.rs
│   │   ├── settings.rs        # persistent JSON settings + NetworkChoice
│   │   ├── policy.rs          # scheme classify + safe_csp_for_ant()
│   │   ├── cache.rs           # redb-backed LRU + TTL
│   │   ├── archive.rs         # ant-site/1 manifest format
│   │   ├── wallet.rs          # Argon2id + ChaCha20-Poly1305 keystore
│   │   ├── preview.rs         # pre-upload analysis + clearnet scan + render bundling
│   │   ├── antnet.rs          # net backend enum (Stub | Real)
│   │   ├── antnet/
│   │   │   ├── stub.rs        # FS dev mock
│   │   │   └── real.rs        # ant-core wrapper + mainnet bootstrap peers
│   │   ├── protocol.rs        # ant:// scheme handler + base-href injection
│   │   ├── upload.rs          # file + dir upload helpers
│   │   └── commands.rs        # #[tauri::command] surface
│   └── tests/
│       └── roundtrip_stub.rs  # 7 integration tests (stub-net)
├── src-ui/                    # static frontend (no build step)
│   ├── index.html
│   ├── style.css
│   └── main.js                # NAV stack, settings, upload, preview UI
├── examples/
│   ├── manga.html             # single-file demo (PNG inlined)
│   ├── manga-site/            # multi-file demo
│   ├── sample-site/           # diagnostic page
│   └── autonomi_manga.png     # source image
└── scripts/
    ├── make_icons.py          # procedural ant-silhouette icon generator
    └── bundle_single_html.py  # multi-file → single-HTML bundler
```

## Roadmap

See `CONCEPT.md`. M0–M7 done. Open:
- mobile builds (`cargo tauri android` / `ios`)
- mutable-pointer mode (Arbitrum analog of `RepoPointer.sol` for sites
  whose URL stays constant across updates)
- per-origin storage partitioning so each XOR is a distinct browser
  origin for `localStorage` / cookies
- bookmarks + history persistence
- richer preview (CSS `url()` and `@font-face` resolution into the
  render-preview iframe)

## Known limitations of v0.1

- **Origin tuple shared across XORs**: the platform's WebView rewrites
  the *Origin header* to `ant://localhost` on Linux/macOS/iOS and
  `http://ant.localhost` on Windows/Android, regardless of the URL the
  page loaded from. As a result, `localStorage`, cookies and IndexedDB
  are shared across all `ant://` documents in the same app session.
  Per-XOR isolation is on the v0.2 roadmap (a Rust-proxied storage
  layer keyed on the URL's host).
- **No mobile build yet**: backend code is mobile-friendly; `cargo tauri
  android` / `cargo tauri ios` pipelines need separate NDK / Xcode
  setup.
- **Single-writer publishing**: every site lives at the XOR of its
  manifest blob. To update a site you upload a new manifest → new XOR →
  new URL. Mutable URLs (a contract pointer that always resolves to the
  latest manifest) are v0.2.
- **`approve_token_spend` runs on every upload session** (first call
  per app start). Subsequent uploads in the same session are cheap.

## License

MIT OR Apache-2.0.
