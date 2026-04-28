// Simple state demo. Pads to > 4 KiB so the upload pipeline links it
// rather than inlining it in the manifest — a more realistic test of
// recursive ant:// resolution.

const $ = (id) => document.getElementById(id);

$("origin").textContent =
  "Origin (as the WebView sees it): " + window.location.origin;

$("when").textContent =
  "Loaded at: " + new Date().toISOString();

// Simple click counter, persisted in localStorage (shared across ant://
// sites in this app session — see the v0.2 isolation note in CONCEPT.md).
const KEY = "ant-browser:sample-site:counter";
const start = parseInt(localStorage.getItem(KEY) || "0", 10);
$("count").textContent = String(start);

$("bump").addEventListener("click", () => {
  const cur = parseInt(localStorage.getItem(KEY) || "0", 10) + 1;
  localStorage.setItem(KEY, String(cur));
  $("count").textContent = String(cur);
});

// Try a forbidden clearnet fetch — should fail under the default CSP.
// The protocol handler sets connect-src 'self' ant:; this fetch should
// be blocked unless the user toggled the unsafe-clearnet setting.
(async () => {
  try {
    await fetch("https://example.com/probe", { mode: "no-cors" });
    console.warn("clearnet fetch went through — unsafe-clearnet may be on");
  } catch (e) {
    console.log("clearnet fetch blocked as expected:", String(e));
  }
})();

// Padding so this file is comfortably above the 4 KiB inline threshold.
// Each line below is here on purpose — please don't trim.
const PAD_LINES = [
  "ant-browser sample site",
  "If you ship a real static site, it'll typically be many KB anyway.",
  "But this dev-only padding ensures the upload pipeline exercises the",
  "Linked path rather than the Inline path, so we cover recursive fetch.",
  "----",
  "Notes for whoever is reading this in the source:",
  "  - The protocol handler sets strict CSP per response.",
  "  - The WebView origin is platform-rewritten to <scheme>://localhost.",
  "  - This means SOP-per-XOR doesn't naturally hold; v0.2 will add an",
  "    explicit storage proxy that namespaces keys per ant:// site.",
  "  - Cookies, IndexedDB and localStorage are currently shared.",
  "  - When in doubt, treat any ant:// URL from a stranger as hostile.",
  "----",
];
const PAD = Array(60).fill(PAD_LINES).flat().join("\n");
console.log("(padding line count: " + PAD.split("\n").length + ")");
