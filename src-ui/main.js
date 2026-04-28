// ----- Tauri bridge ----------------------------------------------------
// `app.withGlobalTauri = true` (in tauri.conf.json) injects
// `window.__TAURI__.core.invoke`. Plugin JS APIs are NOT auto-injected;
// we call plugin commands by their IPC name: `plugin:<name>|<cmd>`.

if (!window.__TAURI__ || !window.__TAURI__.core || !window.__TAURI__.core.invoke) {
  document.body.innerHTML =
    '<div style="font:14px/1.5 system-ui;padding:2rem;color:#eee;background:#222;height:100vh">' +
    '<h1>Frontend bridge missing</h1>' +
    '<p>window.__TAURI__.core.invoke is undefined. Check that ' +
    '<code>app.withGlobalTauri</code> is <code>true</code> in ' +
    '<code>src-tauri/tauri.conf.json</code> and rebuild.</p>' +
    '</div>';
  throw new Error("__TAURI__ not injected");
}

const { invoke } = window.__TAURI__.core;

// Wrapper for the dialog plugin's open command.
// Tauri 2 dialog plugin: invoke("plugin:dialog|open", { options: {...} })
// Returns the picked path as a string, an array of strings (multi),
// or null on cancel.
async function pickFile(opts) {
  return invoke("plugin:dialog|open", {
    options: {
      directory: false,
      multiple:  false,
      ...opts,
    },
  });
}
async function pickDir() {
  return invoke("plugin:dialog|open", {
    options: { directory: true, multiple: false },
  });
}

// ---------- DOM ---------------------------------------------------------
const $    = (id) => document.getElementById(id);
const addr     = $("addr");
const form     = $("addr-form");
const viewport = $("viewport");
const welcome  = $("welcome");
const frame    = $("frame");
const banner   = $("unsafe-banner");

// ---------- Navigation --------------------------------------------------
//
// We maintain our own URL stack instead of leaning on `window.history`.
// The address-bar belongs to the chrome; the page lives in an iframe with
// its own internal history. The chrome's `history.back()` would roll the
// chrome itself back, not the iframe — so back/forward gets wired to a
// custom stack that drives the iframe's `src`.
const NAV = {
  stack: [],
  cursor: -1,
  /** Set the iframe + address bar without touching the stack. */
  apply(url) {
    welcome.classList.add("hidden");
    viewport.dataset.empty = "false";
    viewport.src = url;
    addr.value = url;
    this.updateButtons();
  },
  push(url) {
    if (this.stack[this.cursor] === url) return;        // no-op duplicate
    this.stack.length = this.cursor + 1;                // truncate forward
    this.stack.push(url);
    this.cursor = this.stack.length - 1;
    this.updateButtons();
  },
  back() {
    if (this.cursor <= 0) return;
    this.cursor--;
    this.apply(this.stack[this.cursor]);
  },
  forward() {
    if (this.cursor >= this.stack.length - 1) return;
    this.cursor++;
    this.apply(this.stack[this.cursor]);
  },
  current() { return this.stack[this.cursor]; },
  updateButtons() {
    $("back").disabled    = this.cursor <= 0;
    $("forward").disabled = this.cursor >= this.stack.length - 1;
  },
};

function canonicalize(input) {
  let url = (input || "").trim();
  if (!url) return null;
  let m;
  if ((m = url.match(/^([0-9a-fA-F]{64})(\/.*)?$/))) {
    return `ant://${m[1].toLowerCase()}${m[2] || "/"}`;
  } else if ((m = url.match(/^ant:\/\/localhost\/([0-9a-fA-F]{64})(\/.*)?$/))) {
    return `ant://${m[1].toLowerCase()}${m[2] || "/"}`;
  } else if ((m = url.match(/^ant:\/\/([0-9a-fA-F]{64})(\/.*)?$/))) {
    return `ant://${m[1].toLowerCase()}${m[2] || "/"}`;
  } else if (url.startsWith("ant://")) {
    return url;
  }
  return null;
}

function navigateTo(input) {
  const url = canonicalize(input);
  if (url === null) {
    alert("Only ant:// URLs are allowed in the address bar.");
    return;
  }
  NAV.apply(url);
  NAV.push(url);
}

form.addEventListener("submit", (e) => {
  e.preventDefault();
  navigateTo(addr.value);
});
$("reload").addEventListener("click", () => {
  const cur = NAV.current();
  if (cur) viewport.src = cur;
  else if (viewport.src && viewport.src !== "about:blank") viewport.src = viewport.src;
});
$("back").addEventListener("click",    () => NAV.back());
$("forward").addEventListener("click", () => NAV.forward());

// In-iframe navigations (clicks on <a href="ant://...">) don't go through
// our `navigateTo`. Track them by inspecting the iframe's location after
// each `load` event. Same-origin (both are platform-rewritten to
// ant://localhost) so the read is allowed.
viewport.addEventListener("load", () => {
  try {
    const u = viewport.contentWindow && viewport.contentWindow.location.href;
    if (!u || u === "about:blank") return;
    if (!u.startsWith("ant:")) return;
    if (u !== NAV.current()) {
      addr.value = u;
      NAV.push(u);
    }
  } catch (_e) {
    // cross-origin fall-through — leave the address bar alone
  }
});

// initial state of nav buttons
NAV.updateButtons();

// ---------- Welcome quick-actions --------------------------------------
document.querySelectorAll("[data-action]").forEach((el) => {
  el.addEventListener("click", () => {
    const a = el.dataset.action;
    if (a === "open-upload")   openUpload();
    if (a === "open-settings") openSettings();
  });
});

// ---------- Settings ---------------------------------------------------
const settingsModal = $("settings-modal");
$("settings").addEventListener("click", openSettings);
$("settings-cancel").addEventListener("click", () => settingsModal.hidden = true);
$("settings-save").addEventListener("click", saveSettings);

let lastSavedNetwork = null;

async function openSettings() {
  try {
    const s     = await invoke("settings_get");
    const stats = await invoke("cache_stats");
    const have  = await invoke("wallet_exists");

    $("cfg-cache-max").value = s.cache_max_mb;
    $("cfg-cache-ttl").value = s.cache_ttl_days;
    $("cfg-bootstrap").value = (s.bootstrap_peers || []).join("\n");
    $("cfg-loopback").checked = !!s.allow_loopback;
    $("cfg-unsafe").checked   = !!s.unsafe_clearnet;
    $("cfg-network").value    = s.network || "mainnet";
    lastSavedNetwork = s.network || "mainnet";

    $("cache-used").textContent    = humanBytes(stats.bytes);
    $("cache-entries").textContent = stats.entries;

    $("wallet-status").textContent = have ? "imported (encrypted at rest)" : "no wallet";
    $("wallet-status").className   = have ? "" : "muted";

    settingsModal.hidden = false;
  } catch (e) {
    alert("Failed to load settings: " + String(e));
  }
}

async function saveSettings() {
  const networkChoice = $("cfg-network").value || "mainnet";
  const next = {
    cache_max_mb:    parseInt($("cfg-cache-max").value || "500", 10),
    cache_ttl_days:  parseInt($("cfg-cache-ttl").value || "0", 10),
    bootstrap_peers: $("cfg-bootstrap").value
      .split("\n").map(s => s.trim()).filter(Boolean),
    allow_loopback:  $("cfg-loopback").checked,
    unsafe_clearnet: $("cfg-unsafe").checked,
    network:         networkChoice,
  };

  if (next.unsafe_clearnet) {
    const ok = confirm(
      "Are you sure you want to enable unsafe clearnet content?\n\n" +
      "This relaxes the network sandbox and lets ant:// pages load " +
      "http(s):// resources. Trackers and exfiltration become possible. " +
      "You will see a red border around the window while this is on."
    );
    if (!ok) {
      $("cfg-unsafe").checked = false;
      next.unsafe_clearnet = false;
    }
  }

  if ((next.network === "devnet" || next.network === "custom") &&
      next.bootstrap_peers.length === 0) {
    alert(`Network "${next.network}" requires at least one bootstrap peer ` +
          `in the form host:port.`);
    return;
  }

  try {
    await invoke("settings_set", { settings: next });
    applyUnsafeUI(next.unsafe_clearnet);
    settingsModal.hidden = true;
    if (lastSavedNetwork !== null && lastSavedNetwork !== next.network) {
      alert("Network changed. Restart ant-browser for the change to take effect.");
    }
  } catch (e) {
    alert("Save failed: " + String(e));
  }
}

$("cache-purge").addEventListener("click", async () => {
  if (!confirm("Purge the entire blob cache?")) return;
  try {
    await invoke("cache_purge");
    const stats = await invoke("cache_stats");
    $("cache-used").textContent    = humanBytes(stats.bytes);
    $("cache-entries").textContent = stats.entries;
  } catch (e) {
    alert("Purge failed: " + String(e));
  }
});

function applyUnsafeUI(on) {
  frame.classList.toggle("unsafe", !!on);
  banner.hidden = !on;
}

// ---------- Wallet -----------------------------------------------------
const walletModal = $("wallet-modal");
$("wallet-import").addEventListener("click",  () => { walletModal.hidden = false; });
$("wallet-cancel").addEventListener("click",  () => { walletModal.hidden = true; });
$("wallet-forget").addEventListener("click", async () => {
  if (!confirm("Forget the wallet? This deletes the encrypted key file.")) return;
  await invoke("wallet_forget");
  $("wallet-status").textContent = "no wallet";
});

$("wallet-save").addEventListener("click", async () => {
  const pk  = $("wallet-pk").value.trim();
  const p1  = $("wallet-pw1").value;
  const p2  = $("wallet-pw2").value;
  const err = $("wallet-error");
  err.hidden = true;
  if (p1 !== p2) {
    err.textContent = "Passwords do not match.";
    err.hidden = false;
    return;
  }
  try {
    await invoke("wallet_import", { privkey: pk, password: p1 });
    $("wallet-pk").value = $("wallet-pw1").value = $("wallet-pw2").value = "";
    walletModal.hidden = true;
    $("wallet-status").textContent = "imported (encrypted at rest)";
    $("wallet-status").className   = "";
  } catch (e) {
    err.textContent = String(e);
    err.hidden = false;
  }
});

// ---------- Upload -----------------------------------------------------
const uploadModal = $("upload-modal");
let uploadKind = null;
let uploadPath = null;

function openUpload() { uploadModal.hidden = false; resetUpload(); }
$("upload").addEventListener("click", openUpload);
$("upload-cancel").addEventListener("click", () => { uploadModal.hidden = true; });

function resetUpload() {
  uploadKind = null;
  uploadPath = null;
  $("upload-pick-info").textContent = "Nothing selected.";
  $("upload-password").value = "";
  $("upload-status").textContent = "";
  $("upload-go").disabled = true;
  $("upload-result").hidden = true;
  $("preview-panel").hidden = true;
  $("preview-render-wrap").hidden = true;
  const r = $("preview-render");
  r.removeAttribute("srcdoc");
}

$("pick-file").addEventListener("click", async () => {
  try {
    const sel = await pickFile({
      filters: [
        { name: "Web", extensions: ["html", "htm"] },
        { name: "Any", extensions: ["*"] },
      ],
    });
    if (!sel) return;
    uploadKind = "file";
    uploadPath = typeof sel === "string" ? sel : sel.path || sel[0];
    $("upload-pick-info").textContent = `File: ${uploadPath}`;
    await loadPreview();
  } catch (e) {
    alert("File picker failed: " + String(e));
  }
});

$("pick-dir").addEventListener("click", async () => {
  try {
    const sel = await pickDir();
    if (!sel) return;
    uploadKind = "dir";
    uploadPath = typeof sel === "string" ? sel : sel.path || sel[0];
    $("upload-pick-info").textContent = `Folder: ${uploadPath}`;
    await loadPreview();
  } catch (e) {
    alert("Folder picker failed: " + String(e));
  }
});

async function loadPreview() {
  $("upload-status").textContent = "Analyzing…";
  $("upload-go").disabled = true;
  try {
    const p = await invoke("upload_preview", { path: uploadPath });
    renderPreview(p);
    $("upload-status").textContent = "";
    $("upload-go").disabled = false;
  } catch (e) {
    $("upload-status").textContent = "Preview failed: " + String(e);
  }
}

function renderPreview(p) {
  $("preview-panel").hidden = false;

  // Warnings
  const wbox = $("preview-warnings");
  const wlist = $("preview-warnings-list");
  wlist.innerHTML = "";
  const blocks = (p.clearnet_warnings || []).filter(w => w.severity === "block");
  const warns  = (p.clearnet_warnings || []).filter(w => w.severity === "warn");
  if ((p.clearnet_warnings || []).length === 0) {
    wbox.hidden = true;
  } else {
    wbox.hidden = false;
    for (const w of [...blocks, ...warns]) {
      const li = document.createElement("li");
      li.className = w.severity === "block" ? "warn-sev-block" : "warn-sev-warn";
      li.innerHTML =
        `<span class="warn-kind">${escapeHtml(w.kind)}</span>` +
        `<code>${escapeHtml(w.file)}:${w.line}</code> → ` +
        `<code>${escapeHtml(w.url)}</code>`;
      wlist.appendChild(li);
    }
  }

  // Summary
  const sizeStr = humanBytes(p.total_bytes);
  if (p.kind === "file") {
    $("preview-summary").textContent =
      `Single file · ${sizeStr} · uploaded as 1 blob.`;
  } else {
    $("preview-summary").textContent =
      `Folder · ${p.entries.length} files · ${sizeStr} · ` +
      `${p.will_link} blob(s) + manifest (~${humanBytes(p.manifest_size_estimate)}); ` +
      `${p.will_inline} small file(s) inlined.`;
  }

  // File list
  const flist = $("preview-files");
  flist.innerHTML = "";
  for (const e of p.entries) {
    const li = document.createElement("li");
    const badge = document.createElement("span");
    badge.className = "badge " + (e.will_inline ? "badge-inline" : "badge-link");
    badge.textContent = e.will_inline ? "inline" : "linked";
    const meta = document.createElement("span");
    meta.textContent = `${humanBytes(e.size)} · ${e.mime}`;
    const path = document.createElement("span");
    path.textContent = e.rel_path;
    path.style.flex = "1";
    li.appendChild(path);
    li.appendChild(meta);
    li.appendChild(badge);
    flist.appendChild(li);
  }

  // Render preview (single HTML only)
  const wrap = $("preview-render-wrap");
  if (p.render_preview_html) {
    wrap.hidden = false;
    const iframe = $("preview-render");
    iframe.setAttribute("srcdoc", p.render_preview_html);
  } else {
    wrap.hidden = true;
  }
}

function escapeHtml(s) {
  return String(s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

$("upload-go").addEventListener("click", async () => {
  if (!uploadKind || !uploadPath) return;
  const pw = $("upload-password").value;
  if (!pw) { $("upload-status").textContent = "Password required."; return; }

  $("upload-status").textContent = "Uploading…";
  $("upload-go").disabled = true;
  try {
    const cmd = uploadKind === "file" ? "upload_file" : "upload_dir";
    const res = await invoke(cmd, { path: uploadPath, password: pw });
    $("upload-url-out").textContent = res.url;
    $("upload-status").textContent =
      `${res.kind}: ${res.blob_count} blob(s), ${humanBytes(res.total_bytes)}`;
    $("upload-result").hidden = false;
  } catch (e) {
    $("upload-status").textContent = "Failed: " + String(e);
    $("upload-go").disabled = false;
  }
});

$("upload-copy").addEventListener("click", async () => {
  const url = $("upload-url-out").textContent;
  try {
    await navigator.clipboard.writeText(url);
    $("upload-status").textContent = "Copied URL to clipboard.";
  } catch (e) {
    // Some WebViews refuse clipboard.writeText without a user gesture/permission.
    $("upload-status").textContent = "Copy failed; select & copy manually: " + url;
  }
});
$("upload-go-there").addEventListener("click", () => {
  const url = $("upload-url-out").textContent;
  uploadModal.hidden = true;
  navigateTo(url);
});

// ---------- Helpers ----------------------------------------------------
function humanBytes(n) {
  if (!n || n < 1024) return `${n || 0} B`;
  const u = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
  return `${v.toFixed(1)} ${u[i]}`;
}

// ---------- Boot -------------------------------------------------------
(async () => {
  try {
    const label = await invoke("backend_label");
    $("backend-kind").textContent = label;
  } catch (e) {
    $("backend-kind").textContent = "error: " + String(e);
    console.error("backend_label failed:", e);
  }
  try {
    const s = await invoke("settings_get");
    applyUnsafeUI(s.unsafe_clearnet);
  } catch (e) {
    console.error("settings_get failed:", e);
  }
})();
