# Manhwa WASM Extensions Repository (`manhwa-ext`)

A lightweight, PC-native **Rust + WebAssembly (`.wasm`)** manhwa/manga extensions repository inspired by [Keiyoushi / Tachiyomi](https://github.com/keiyoushi/extensions-source).

Designed to be consumed directly in-process by any desktop app, CLI, or separate MCP server via `wasmi` + `reqwest` — **zero JVM, zero Android runtime, zero external proxy/API server**.

---

## Architecture

| Crate / Directory | Purpose |
|---|---|
| `crates/ext-sdk` | Core `Source` trait, `HttpClient` trait, data models (`Work`, `Chapter`, `Page`, `FilterSpec`, `RepoIndex`), HTML & Arabic/English date helpers (`parse_date_ms`), and the `export_source!` WASM ABI macro. |
| `crates/multisrc` | Reusable Keiyoushi-style site templates: `Madara`, `MangaThemesia`, `Iken`, `ZeistManga`, `MMRCMS`, `Keyoapp`, `MangaCatalog`, `Guya`. |
| `crates/ext-host` | Embeddable Rust host runtime (`WasmExtension` via fuel-bounded `wasmi`, persistent `reqwest` cookie jar + connection pool, domain-scoped cookies, HTTP/HTTPS URL policy, per-host rate limiter + idempotent `429`/`503` retry, `download_page`, atomic SHA-256 `RepoManager`, and `DomainSync` self-heal). |
| `crates/ext-cli` | `manhwa-ext` CLI for inspecting, running, filtering, downloading chapters, live-testing, verifying SHA-256 integrity, syncing domains, and generating `index.min.json`. |
| `templates/tpl-*` | 8 shared template `.wasm` modules parameterized via host settings (`base_url`, `id`, `name`, `lang`). |
| `sources/ar/*`, `sources/en/*` | Standalone custom & flagship extensions compiled to `wasm32-unknown-unknown`. |
| `catalog/` | Template-based extension catalog (`en_templates.json`) and live test snapshot (`test_results.txt`). |
| `dist/` | Published repo artifacts (`index.min.json`, `cloudflare.min.json`, `all.min.json`, `wasm/*.wasm`). |

---

## Published Indexes

- **`dist/index.min.json`**: Live-verified working extensions (`popular`, `details`, `chapters`, `pages`, plus `latest`/`search`).
- **`dist/cloudflare.min.json`**: Cloudflare-protected extensions tagged with `"requires_cookie": true` (supply your own browser `cookie` + `user_agent` settings).
- **`dist/all.min.json`**: Full catalog of all built extensions.

---

## Building & Verifying

Requires Rust with the `wasm32-unknown-unknown` target:

```bash
rustup target add wasm32-unknown-unknown
bash scripts/build_all.sh
python3 scripts/filter_live_index.py dist catalog/test_results.txt
./target/release/manhwa-ext verify --index dist/index.min.json --dist-dir dist
```

---

## CLI Usage (`manhwa-ext`)

```bash
# Inspect a compiled extension manifest
manhwa-ext inspect dist/wasm/ext-ar-teamx.wasm

# Query available search filters
manhwa-ext run dist/wasm/ext-ar-azora.wasm --op filters

# Search with filters (with automatic Keiyoushi domain self-heal on network error)
manhwa-ext run dist/wasm/ext-ar-azora.wasm --op search --query "nano" --filter sort=totalViews

# List chapters (add `show_locked_chapters=true` in settings to include locked chapters marked `locked: true`)
manhwa-ext run dist/wasm/ext-ar-azora.wasm --op chapters --url "https://azorafly.com/series/nano-machine-s#425"

# Download all pages of a chapter (with Referer & persistent cookies)
manhwa-ext download dist/wasm/ext-ar-azora.wasm \
  --url "https://azorafly.com/series/nano-machine-s/chapter-1#24235" \
  --out ./downloads/ch1

# Use a Cloudflare-protected extension with your browser cookie + User-Agent
manhwa-ext run dist/wasm/ext-ar-mangalek.wasm --op popular \
  --cookie "cf_clearance=..." \
  --user-agent "Mozilla/5.0 ..."

# Verify SHA-256 checksums of all `.wasm` binaries referenced by an index
manhwa-ext verify --index dist/index.min.json --dist-dir dist

# Refresh domains from Keiyoushi upstream
manhwa-ext sync-domains --cache dist/domains_cache.json --index dist/all.min.json
```

---

## Consuming from an External MCP Server or Desktop App (`manhwa-ext-host`)

Both standalone extensions and shared template extensions (`tpl-*.wasm`) follow the same lifecycle:
`fetch_index` -> `install` (verifies SHA-256 atomically) -> pass `entry.default_settings` -> `invoke_with_self_heal`:

```rust
use manhwa_ext_host::{DomainSync, RepoManager, WasmExtension};
use manhwa_ext_sdk::{SourceRequest, SourceResponse};

let repo_base = "https://raw.githubusercontent.com/monesir/ManhwaExtensions/repo";
let manager = RepoManager::new("./installed_exts")?;
let index = manager.fetch_index(&format!("{repo_base}/index.min.json"))?;

let entry = index
    .extensions
    .iter()
    .find(|e| e.id == "ar.azora")
    .expect("extension found");

let wasm_path = manager.install(repo_base, entry)?;
let mut settings = entry.default_settings.clone();
// Optional: settings.insert("show_locked_chapters".into(), "true".into());

let mut ext = WasmExtension::from_file(&wasm_path, settings)?;
let mut sync = DomainSync::new("./domains_cache.json")?;

let resp = ext.invoke_with_self_heal(&entry.id, SourceRequest::Popular { page: 1 }, &mut sync)?;
if let SourceResponse::Works(paged) = resp {
    println!("Found {} works", paged.items.len());
}
```

---

## Domain Auto-Sync (GitHub Actions + Local Self-Heal)

1. **GitHub Action (`.github/workflows/sync-domains.yml`)** runs daily at `04:00 UTC`, syncs updated domains from Keiyoushi's upstream `index.json`, commits any changes, and triggers `build-repo.yml` directly via `workflow_call` to rebuild, verify SHA-256, and republish `repo`.
2. **Local Self-Heal (`WasmExtension::invoke_with_self_heal`)** automatically refreshes the local `domains_cache.json` on network errors and retries if the upstream domain actually changed.
