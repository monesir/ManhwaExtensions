use clap::{Parser, Subcommand};
use manhwa_ext_host::{DomainSync, WasmExtension, sha256_hex};
use manhwa_ext_sdk::{RepoExtensionEntry, RepoIndex, SearchQuery, SourceRequest, SourceResponse};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(name = "manhwa-ext", about = "Local Rust WASM manhwa extension runner, tester & repo indexer")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Print the manifest of a compiled `.wasm` extension
    Inspect {
        wasm: PathBuf,
    },
    /// Generate `index.min.json` from standalone `.wasm` files + optional template catalog JSONs
    Index {
        #[arg(long)]
        wasm_dir: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "wasm")]
        prefix: String,
        #[arg(long)]
        catalog: Vec<PathBuf>,
    },
    /// Run a single live request against a compiled `.wasm` extension
    Run {
        wasm: PathBuf,
        #[arg(long)]
        op: String,
        #[arg(long)]
        query: Option<String>,
        /// Repeatable search filter as `key=value` (e.g. `--filter sort=views --filter status=on-going`)
        #[arg(long = "filter")]
        filters: Vec<String>,
        #[arg(long)]
        url: Option<String>,
        #[arg(long, default_value_t = 1)]
        page: u32,
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long)]
        cookie: Option<String>,
        #[arg(long)]
        user_agent: Option<String>,
        #[arg(long, default_value = "dist/domains_cache.json")]
        domains_cache: PathBuf,
        #[arg(long, default_value_t = false)]
        no_self_heal: bool,
    },
    /// Download all page images of a chapter into an output directory
    Download {
        wasm: PathBuf,
        #[arg(long)]
        url: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long)]
        cookie: Option<String>,
        #[arg(long)]
        user_agent: Option<String>,
    },
    /// Live end-to-end test extensions from a directory OR from `index.min.json`
    TestAll {
        #[arg(long)]
        wasm_dir: Option<PathBuf>,
        #[arg(long)]
        index: Option<PathBuf>,
        #[arg(long, default_value = "dist")]
        dist_dir: PathBuf,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        filter: Option<String>,
    },
    /// Verify every `.wasm` file referenced by an index JSON exists and matches its SHA-256 digest
    Verify {
        #[arg(long)]
        index: PathBuf,
        #[arg(long, default_value = "dist")]
        dist_dir: PathBuf,
    },
    /// Refresh local Keiyoushi domain cache and update `base_url` entries in a local index JSON
    SyncDomains {
        #[arg(long, default_value = "dist/domains_cache.json")]
        cache: PathBuf,
        #[arg(long)]
        index: Option<PathBuf>,
    },
}

#[derive(Debug, Deserialize)]
struct CatalogEntry {
    id: String,
    name: String,
    lang: String,
    base_url: String,
    #[serde(default = "default_one")]
    version_code: u32,
    #[serde(default = "default_ver")]
    version: String,
    #[serde(default)]
    nsfw: bool,
    template: String,
    #[serde(default)]
    settings: BTreeMap<String, String>,
    #[serde(default)]
    icon_url: Option<String>,
}

fn default_icon_url(base_url: &str) -> Option<String> {
    let host = base_url
        .split("://")
        .nth(1)
        .unwrap_or(base_url)
        .split('/')
        .next()
        .filter(|h| !h.is_empty())?;
    Some(format!("https://www.google.com/s2/favicons?domain={host}&sz=128"))
}

fn default_one() -> u32 {
    1
}

fn default_ver() -> String {
    "0.1.0".to_string()
}

fn short_err(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    s.chars().take(70).collect()
}

fn test_one(path: &Path, settings: BTreeMap<String, String>) {
    let ext = match WasmExtension::from_file(path, settings) {
        Ok(e) => e,
        Err(e) => {
            println!("FAIL_LOAD | {} | {}", path.display(), short_err(e));
            return;
        }
    };
    let manifest = match ext.manifest() {
        Ok(m) => m,
        Err(e) => {
            println!("FAIL_MANIFEST | {} | {}", path.display(), short_err(e));
            return;
        }
    };

    // 1. Popular
    let mut sample_works: Vec<(String, String)> = Vec::new();
    let pop_res = match ext.invoke(SourceRequest::Popular { page: 1 }) {
        Ok(SourceResponse::Works(w)) if !w.items.is_empty() => {
            for item in w.items.iter().take(3) {
                sample_works.push((item.url.clone(), item.title.clone()));
            }
            format!("OK({})", w.items.len())
        }
        Ok(SourceResponse::Works(_)) => "EMPTY(0)".to_string(),
        Ok(_) => "BAD_TYPE".to_string(),
        Err(e) => format!("ERR({})", short_err(e)),
    };

    // 2. Latest
    let lat_res = if !manifest.supports_latest {
        "SKIP".to_string()
    } else {
        match ext.invoke(SourceRequest::Latest { page: 1 }) {
            Ok(SourceResponse::Works(w)) if !w.items.is_empty() => {
                if sample_works.is_empty() {
                    for item in w.items.iter().take(3) {
                        sample_works.push((item.url.clone(), item.title.clone()));
                    }
                }
                format!("OK({})", w.items.len())
            }
            Ok(SourceResponse::Works(_)) => "EMPTY(0)".to_string(),
            Ok(_) => "BAD_TYPE".to_string(),
            Err(e) => format!("ERR({})", short_err(e)),
        }
    };

    // 3. Search
    let search_term = sample_works
        .first()
        .and_then(|(_, t)| t.split_whitespace().find(|w| w.chars().count() >= 3))
        .unwrap_or("a")
        .to_string();
    let search_res = match ext.invoke(SourceRequest::Search {
        query: SearchQuery {
            query: search_term,
            page: 1,
            filters: BTreeMap::new(),
        },
    }) {
        Ok(SourceResponse::Works(w)) if !w.items.is_empty() => format!("OK({})", w.items.len()),
        Ok(SourceResponse::Works(_)) => "EMPTY(0)".to_string(),
        Ok(_) => "BAD_TYPE".to_string(),
        Err(e) => format!("ERR({})", short_err(e)),
    };

    // 4. Details & 5. Chapters & 6. Pages
    let mut details_res = "SKIP".to_string();
    let mut ch_res = "SKIP".to_string();
    let mut pages_res = "SKIP".to_string();

    if let Some((first_url, _)) = sample_works.first() {
        details_res = match ext.invoke(SourceRequest::WorkDetails {
            work_url: first_url.clone(),
        }) {
            Ok(SourceResponse::Work(w)) if !w.title.is_empty() => "OK".to_string(),
            Ok(SourceResponse::Work(_)) => "EMPTY".to_string(),
            Ok(_) => "BAD_TYPE".to_string(),
            Err(e) => format!("ERR({})", short_err(e)),
        };

        let mut sample_ch_url: Option<String> = None;
        for (work_url, _) in &sample_works {
            match ext.invoke(SourceRequest::ChapterList {
                work_url: work_url.clone(),
            }) {
                Ok(SourceResponse::Chapters(chs)) if !chs.is_empty() => {
                    let chosen = chs.iter().find(|c| !c.locked).unwrap_or(&chs[0]);
                    sample_ch_url = Some(chosen.url.clone());
                    ch_res = format!("OK({})", chs.len());
                    break;
                }
                Ok(SourceResponse::Chapters(_)) => {
                    ch_res = "EMPTY(0)".to_string();
                }
                Ok(_) => {
                    ch_res = "BAD_TYPE".to_string();
                    break;
                }
                Err(e) => {
                    ch_res = format!("ERR({})", short_err(e));
                    break;
                }
            }
        }

        if let Some(ch_url) = sample_ch_url {
            pages_res = match ext.invoke(SourceRequest::PageList {
                chapter_url: ch_url,
            }) {
                Ok(SourceResponse::Pages(p)) if !p.is_empty() => format!("OK({})", p.len()),
                Ok(SourceResponse::Pages(_)) => "EMPTY(0)".to_string(),
                Ok(_) => "BAD_TYPE".to_string(),
                Err(e) => format!("ERR({})", short_err(e)),
            };
        }
    }

    println!(
        "{:28} | {:14} | pop={:10} | lat={:10} | srch={:10} | det={:6} | ch={:10} | pg={}",
        manifest.id,
        manifest.template.as_deref().unwrap_or("custom"),
        pop_res,
        lat_res,
        search_res,
        details_res,
        ch_res,
        pages_res
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Inspect { wasm } => {
            let ext = WasmExtension::from_file(&wasm, BTreeMap::new())?;
            let manifest = ext.manifest()?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
        }
        Commands::Index {
            wasm_dir,
            output,
            prefix,
            catalog,
        } => {
            let mut entries = Vec::new();
            let mut seen_ids = BTreeSet::new();
            let mut template_hashes: BTreeMap<String, (String, String)> = BTreeMap::new();

            for entry in fs::read_dir(&wasm_dir)? {
                let path = entry?.path();
                if path.extension().and_then(|e| e.to_str()) != Some("wasm") {
                    continue;
                }
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("extension.wasm")
                    .to_string();
                let bytes = fs::read(&path)?;
                let sha256 = sha256_hex(&bytes);

                if let Some(tpl) = file_name
                    .strip_prefix("tpl-")
                    .and_then(|s| s.strip_suffix(".wasm"))
                {
                    template_hashes.insert(
                        tpl.to_string(),
                        (
                            format!("{}/{file_name}", prefix.trim_end_matches('/')),
                            sha256,
                        ),
                    );
                    continue;
                }

                let ext = WasmExtension::from_bytes(&bytes, BTreeMap::new())?;
                let manifest = ext.manifest()?;
                seen_ids.insert(manifest.id.clone());
                let icon_url = manifest
                    .icon_url
                    .or_else(|| default_icon_url(&manifest.base_url));
                entries.push(RepoExtensionEntry {
                    id: manifest.id,
                    name: manifest.name,
                    lang: manifest.lang,
                    base_url: manifest.base_url,
                    version_code: manifest.version_code,
                    version: manifest.version,
                    nsfw: manifest.nsfw,
                    template: manifest.template,
                    wasm_path: format!("{}/{file_name}", prefix.trim_end_matches('/')),
                    sha256,
                    default_settings: BTreeMap::new(),
                    requires_cookie: false,
                    icon_url,
                });
            }

            for cat_path in catalog {
                let text = fs::read_to_string(&cat_path)?;
                let items: Vec<CatalogEntry> = serde_json::from_str(&text)?;
                for item in items {
                    if seen_ids.contains(&item.id) {
                        continue;
                    }
                    let Some((wasm_path, sha256)) = template_hashes.get(&item.template) else {
                        return Err(format!(
                            "catalog entry '{}' references missing template 'tpl-{}.wasm'",
                            item.id, item.template
                        )
                        .into());
                    };
                    let mut settings = item.settings;
                    settings.insert("id".to_string(), item.id.clone());
                    settings.insert("name".to_string(), item.name.clone());
                    settings.insert("lang".to_string(), item.lang.clone());
                    settings.insert("base_url".to_string(), item.base_url.clone());
                    seen_ids.insert(item.id.clone());
                    let icon_url = item
                        .icon_url
                        .or_else(|| default_icon_url(&item.base_url));
                    entries.push(RepoExtensionEntry {
                        id: item.id,
                        name: item.name,
                        lang: item.lang,
                        base_url: item.base_url,
                        version_code: item.version_code,
                        version: item.version,
                        nsfw: item.nsfw,
                        template: Some(item.template),
                        wasm_path: wasm_path.clone(),
                        sha256: sha256.clone(),
                        default_settings: settings,
                        requires_cookie: false,
                        icon_url,
                    });
                }
            }

            entries.sort_by(|a, b| a.id.cmp(&b.id));

            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let index = RepoIndex {
                schema_version: 1,
                generated_at: format!("{now}"),
                extensions: entries,
            };

            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&output, serde_json::to_string(&index)?)?;
            println!(
                "Generated {} with {} extension(s).",
                output.display(),
                index.extensions.len()
            );
        }
        Commands::Run {
            wasm,
            op,
            query,
            filters,
            url,
            page,
            base_url,
            cookie,
            user_agent,
            domains_cache,
            no_self_heal,
        } => {
            let mut settings = BTreeMap::new();
            if let Some(b) = base_url {
                settings.insert("base_url".to_string(), b);
            }
            if let Some(c) = cookie {
                settings.insert("cookie".to_string(), c);
            }
            if let Some(ua) = user_agent {
                settings.insert("user_agent".to_string(), ua);
            }
            let mut filter_map = BTreeMap::new();
            for kv in filters {
                if let Some((k, v)) = kv.split_once('=') {
                    filter_map.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            let mut ext = WasmExtension::from_file(&wasm, settings)?;
            let req = match op.as_str() {
                "popular" => SourceRequest::Popular { page },
                "latest" => SourceRequest::Latest { page },
                "search" => SourceRequest::Search {
                    query: SearchQuery {
                        query: query.unwrap_or_default(),
                        page,
                        filters: filter_map,
                    },
                },
                "details" => SourceRequest::WorkDetails {
                    work_url: url.ok_or("--url is required for details")?,
                },
                "chapters" => SourceRequest::ChapterList {
                    work_url: url.ok_or("--url is required for chapters")?,
                },
                "pages" => SourceRequest::PageList {
                    chapter_url: url.ok_or("--url is required for pages")?,
                },
                "filters" => SourceRequest::FilterList,
                other => return Err(format!("unknown op: {other}").into()),
            };
            let resp = if no_self_heal {
                ext.invoke(req)?
            } else {
                let manifest = ext.manifest()?;
                let mut sync = DomainSync::new(&domains_cache)?;
                ext.invoke_with_self_heal(&manifest.id, req, &mut sync)?
            };
            println!("{}", serde_json::to_string_pretty(&resp)?);
        }
        Commands::Download {
            wasm,
            url,
            out,
            base_url,
            cookie,
            user_agent,
        } => {
            let mut settings = BTreeMap::new();
            if let Some(b) = base_url {
                settings.insert("base_url".to_string(), b);
            }
            if let Some(c) = cookie {
                settings.insert("cookie".to_string(), c);
            }
            if let Some(ua) = user_agent {
                settings.insert("user_agent".to_string(), ua);
            }
            let ext = WasmExtension::from_file(&wasm, settings)?;
            let resp = ext.invoke(SourceRequest::PageList { chapter_url: url })?;
            let pages = match resp {
                SourceResponse::Pages(p) => p,
                _ => return Err("unexpected response type for PageList".into()),
            };
            fs::create_dir_all(&out)?;
            for page in &pages {
                let (bytes, ct) = ext.download_page(page)?;
                let ext_name = match ct.as_deref().unwrap_or("") {
                    s if s.contains("webp") => "webp",
                    s if s.contains("png") => "png",
                    s if s.contains("gif") => "gif",
                    s if s.contains("avif") => "avif",
                    _ => "jpg",
                };
                let filename = format!("{:03}.{ext_name}", page.index + 1);
                fs::write(out.join(&filename), &bytes)?;
                println!(
                    "Saved {} ({} bytes, {})",
                    filename,
                    bytes.len(),
                    ct.as_deref().unwrap_or("unknown")
                );
            }
            println!("Downloaded {} page(s) to {}", pages.len(), out.display());
        }
        Commands::TestAll {
            wasm_dir,
            index,
            dist_dir,
            lang,
            filter,
        } => {
            if let Some(idx_path) = index {
                let text = fs::read_to_string(&idx_path)?;
                let repo: RepoIndex = serde_json::from_str(&text)?;
                for entry in repo.extensions {
                    if let Some(ref l) = lang
                        && entry.lang != *l
                    {
                        continue;
                    }
                    if let Some(ref f) = filter
                        && !entry.id.contains(f.as_str())
                    {
                        continue;
                    }
                    let wasm_path = dist_dir.join(&entry.wasm_path);
                    test_one(&wasm_path, entry.default_settings);
                }
            } else if let Some(dir) = wasm_dir {
                let mut paths: Vec<PathBuf> = fs::read_dir(&dir)?
                    .filter_map(|e| e.ok().map(|x| x.path()))
                    .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("wasm"))
                    .filter(|p| {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        !name.starts_with("tpl-")
                            && filter.as_ref().is_none_or(|f| name.contains(f.as_str()))
                    })
                    .collect();
                paths.sort();
                for p in &paths {
                    test_one(p, BTreeMap::new());
                }
            }
        }
        Commands::Verify { index, dist_dir } => {
            let text = fs::read_to_string(&index)?;
            let repo: RepoIndex = serde_json::from_str(&text)?;
            let mut missing = 0usize;
            let mut mismatched = 0usize;
            for entry in &repo.extensions {
                let p = dist_dir.join(&entry.wasm_path);
                if !p.exists() {
                    eprintln!("MISSING: {} -> {}", entry.id, p.display());
                    missing += 1;
                    continue;
                }
                let bytes = fs::read(&p)?;
                let actual = sha256_hex(&bytes);
                if entry.sha256.len() != 64 || !actual.eq_ignore_ascii_case(&entry.sha256) {
                    eprintln!(
                        "SHA256 MISMATCH: {} ({}) expected={} actual={}",
                        entry.id,
                        entry.wasm_path,
                        entry.sha256,
                        actual
                    );
                    mismatched += 1;
                }
            }
            println!(
                "Verified {} entries in {}: missing={}, mismatched={}",
                repo.extensions.len(),
                index.display(),
                missing,
                mismatched
            );
            if missing > 0 || mismatched > 0 {
                return Err(format!(
                    "verification failed: missing={missing}, mismatched={mismatched}"
                )
                .into());
            }
        }
        Commands::SyncDomains { cache, index } => {
            let mut sync = DomainSync::new(&cache)?;
            let count = sync.refresh()?;
            println!("Synced {count} domains into {}", cache.display());
            if let Some(idx_path) = index {
                let text = fs::read_to_string(&idx_path)?;
                let mut repo: RepoIndex = serde_json::from_str(&text)?;
                let domains = sync.domains()?;
                let mut updated = 0usize;
                for entry in &mut repo.extensions {
                    if let Some(new_url) = domains.get(&entry.id)
                        && *new_url != entry.base_url
                    {
                        println!("Updated {}: {} -> {}", entry.id, entry.base_url, new_url);
                        entry.base_url = new_url.clone();
                        entry
                            .default_settings
                            .insert("base_url".to_string(), new_url.clone());
                        updated += 1;
                    }
                }
                if updated > 0 {
                    fs::write(&idx_path, serde_json::to_string(&repo)?)?;
                }
                println!("Updated {updated} extension domain(s) in {}.", idx_path.display());
            }
        }
    }

    Ok(())
}
