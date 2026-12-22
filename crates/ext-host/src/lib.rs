pub mod domain_sync;

pub use domain_sync::{DomainSync, KEIYOUSHI_INDEX_URL};

use manhwa_ext_sdk::abi::{pack_ptr_len, unpack_ptr_len};
use manhwa_ext_sdk::{
    ExtError, HttpRequest, HttpResponse, InvokeResult, Page, RepoExtensionEntry, RepoIndex,
    SourceManifest, SourceRequest, SourceResponse,
};
use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;
use wasmi::{Caller, Config, Engine, Linker, Module, Store, TypedFunc};

const MAX_GUEST_MSG_BYTES: usize = 16 * 1024 * 1024;
const MAX_HTTP_BODY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
const DEFAULT_FUEL_BUDGET: u64 = 200_000_000;
const SUPPORTED_INDEX_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum HostError {
    #[error("wasm error: {0}")]
    Wasm(#[from] wasmi::Error),
    #[error("wasm linker error: {0}")]
    Linker(#[from] wasmi::errors::LinkerError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("extension error: {0}")]
    Extension(#[from] ExtError),
    #[error("integrity check failed: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("missing wasm export: {0}")]
    MissingExport(&'static str),
    #[error("abi error: {0}")]
    Abi(String),
    #[error("invalid policy: {0}")]
    Policy(String),
}

struct HostState {
    http: Client,
    settings: BTreeMap<String, String>,
    cookie_host: Option<String>,
    rate_limiter: Arc<Mutex<HashMap<String, Instant>>>,
    min_interval: Duration,
}

/// A loaded local `.wasm` extension running inside `wasmi` (zero JVM, zero external server).
/// Shares a single persistent `reqwest::Client` (cookie jar + connection pool), per-host
/// rate limiter, and fuel-bounded WASM execution across all invocations.
pub struct WasmExtension {
    engine: Engine,
    module: Module,
    http: Client,
    settings: BTreeMap<String, String>,
    cookie_host: Option<String>,
    rate_limiter: Arc<Mutex<HashMap<String, Instant>>>,
    min_interval: Duration,
}

impl WasmExtension {
    pub fn from_file(
        path: impl AsRef<Path>,
        settings: BTreeMap<String, String>,
    ) -> Result<Self, HostError> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes, settings)
    }

    pub fn from_bytes(
        wasm_bytes: &[u8],
        settings: BTreeMap<String, String>,
    ) -> Result<Self, HostError> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm_bytes)?;
        let user_agent = settings
            .get("user_agent")
            .cloned()
            .unwrap_or_else(|| "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36".to_string());
        let min_interval_ms = settings
            .get("min_request_interval_ms")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(150);
        let http = Client::builder()
            .user_agent(&user_agent)
            .cookie_store(true)
            .timeout(Duration::from_secs(30))
            .build()?;
        let cookie_host = settings.get("base_url").map(|u| host_key(u));
        Ok(Self {
            engine,
            module,
            http,
            settings,
            cookie_host,
            rate_limiter: Arc::new(Mutex::new(HashMap::new())),
            min_interval: Duration::from_millis(min_interval_ms),
        })
    }

    fn instantiate(&self) -> Result<(Store<HostState>, wasmi::Instance), HostError> {
        let state = HostState {
            http: self.http.clone(),
            settings: self.settings.clone(),
            cookie_host: self.cookie_host.clone(),
            rate_limiter: Arc::clone(&self.rate_limiter),
            min_interval: self.min_interval,
        };
        let mut store = Store::new(&self.engine, state);
        store.set_fuel(DEFAULT_FUEL_BUDGET)?;
        let mut linker = <Linker<HostState>>::new(&self.engine);

        linker.func_wrap(
            "env",
            "host_http_request",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> i64 {
                let result: Result<HttpResponse, ExtError> =
                    match read_guest_memory(&mut caller, ptr, len) {
                        Ok(req_bytes) => match serde_json::from_slice::<HttpRequest>(&req_bytes) {
                            Ok(mut req) => {
                                let data = caller.data();
                                if !req.headers.contains_key("Cookie")
                                    && let Some(cookie) = data.settings.get("cookie")
                                    && !cookie.trim().is_empty()
                                    && cookie_allowed_for_url(data.cookie_host.as_deref(), &req.url)
                                {
                                    req.headers.insert("Cookie".to_string(), cookie.clone());
                                }
                                execute_http(&data.http, &data.rate_limiter, data.min_interval, req)
                            }
                            Err(e) => Err(ExtError::new("bad_http_request", e.to_string())),
                        },
                        Err(msg) => Err(ExtError::new("abi_error", msg)),
                    };
                let resp_bytes = serde_json::to_vec(&result).unwrap_or_default();
                write_to_guest(&mut caller, &resp_bytes)
            },
        )?;

        linker.func_wrap(
            "env",
            "host_get_setting",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> i64 {
                let Ok(key_bytes) = read_guest_memory(&mut caller, ptr, len) else {
                    return 0;
                };
                let key = String::from_utf8_lossy(&key_bytes).to_string();
                match caller.data().settings.get(&key).cloned() {
                    Some(val) => write_to_guest(&mut caller, val.as_bytes()),
                    None => 0,
                }
            },
        )?;

        linker.func_wrap(
            "env",
            "host_log",
            |mut caller: Caller<'_, HostState>, level: i32, ptr: i32, len: i32| {
                if let Ok(msg_bytes) = read_guest_memory(&mut caller, ptr, len) {
                    let msg = String::from_utf8_lossy(&msg_bytes);
                    eprintln!("[ext log level={level}] {msg}");
                }
            },
        )?;

        linker.func_wrap("env", "host_now_ms", || -> i64 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })?;

        let instance = linker
            .instantiate(&mut store, &self.module)?
            .start(&mut store)?;
        Ok((store, instance))
    }

    pub fn set_base_url(&mut self, base_url: impl Into<String>) {
        let cleaned = base_url.into().trim_end_matches('/').to_string();
        self.cookie_host = Some(host_key(&cleaned));
        self.settings.insert("base_url".to_string(), cleaned);
    }

    /// Download a chapter page image using the extension's persistent HTTP client,
    /// user-agent, and the page's required headers (e.g. `Referer`).
    /// Manual cookies are only sent if the image host matches the extension's domain.
    pub fn download_page(&self, page: &Page) -> Result<(Vec<u8>, Option<String>), HostError> {
        validate_http_url(&page.image_url).map_err(HostError::Policy)?;
        throttle_host(&self.rate_limiter, self.min_interval, &page.image_url);
        let mut builder = self
            .http
            .get(&page.image_url)
            .header("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8");
        for (k, v) in &page.headers {
            builder = builder.header(k, v);
        }
        if !page.headers.contains_key("Cookie")
            && let Some(cookie) = self.settings.get("cookie")
            && !cookie.trim().is_empty()
            && cookie_allowed_for_url(self.cookie_host.as_deref(), &page.image_url)
        {
            builder = builder.header("Cookie", cookie);
        }
        let resp = builder.send()?.error_for_status()?;
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let mut bytes = Vec::new();
        resp.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(HostError::Policy(format!(
                "image response exceeded {} byte limit",
                MAX_IMAGE_BYTES
            )));
        }
        Ok((bytes, content_type))
    }

    /// Invoke a request, and if it fails with a network error, refresh the local Keiyoushi
    /// domain cache once and retry ONLY if the upstream site actually changed its domain.
    pub fn invoke_with_self_heal(
        &mut self,
        ext_id: &str,
        request: SourceRequest,
        sync: &mut DomainSync,
    ) -> Result<SourceResponse, HostError> {
        match self.invoke(request.clone()) {
            Ok(resp) => Ok(resp),
            Err(HostError::Extension(e)) if e.code == "network_error" => {
                if sync.refresh().is_ok()
                    && let Ok(Some(new_url)) = sync.get_domain(ext_id)
                {
                    let current = self.settings.get("base_url").map(String::as_str);
                    if current != Some(new_url.as_str()) {
                        self.set_base_url(new_url);
                        return self.invoke(request);
                    }
                }
                Err(HostError::Extension(e))
            }
            Err(e) => Err(e),
        }
    }

    pub fn manifest(&self) -> Result<SourceManifest, HostError> {
        let (mut store, instance) = self.instantiate()?;
        let ext_manifest: TypedFunc<(), i64> = instance
            .get_typed_func(&store, "ext_manifest")
            .map_err(|_| HostError::MissingExport("ext_manifest"))?;
        let packed = ext_manifest.call(&mut store, ())?;
        let bytes = read_and_free_guest(&mut store, &instance, packed)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn invoke(&self, request: SourceRequest) -> Result<SourceResponse, HostError> {
        let (mut store, instance) = self.instantiate()?;
        let alloc: TypedFunc<i32, i32> = instance
            .get_typed_func(&store, "alloc")
            .map_err(|_| HostError::MissingExport("alloc"))?;
        let dealloc: TypedFunc<(i32, i32), ()> = instance
            .get_typed_func(&store, "dealloc")
            .map_err(|_| HostError::MissingExport("dealloc"))?;
        let ext_invoke: TypedFunc<(i32, i32), i64> = instance
            .get_typed_func(&store, "ext_invoke")
            .map_err(|_| HostError::MissingExport("ext_invoke"))?;

        let payload = serde_json::to_vec(&request)?;
        if payload.len() > MAX_GUEST_MSG_BYTES {
            return Err(HostError::Abi("request payload exceeds ABI limit".to_string()));
        }
        let len = payload.len() as i32;
        let ptr = alloc.call(&mut store, len)?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(HostError::MissingExport("memory"))?;
        memory
            .write(&mut store, ptr as usize, &payload)
            .map_err(|e| wasmi::Error::new(e.to_string()))?;

        let packed = ext_invoke.call(&mut store, (ptr, len))?;
        let _ = dealloc.call(&mut store, (ptr, len));

        let resp_bytes = read_and_free_guest(&mut store, &instance, packed)?;
        let result: InvokeResult = serde_json::from_slice(&resp_bytes)?;
        match result {
            InvokeResult::Ok { data } => Ok(data),
            InvokeResult::Err { error } => Err(HostError::Extension(error)),
        }
    }
}

fn validate_http_url(url: &str) -> Result<(), String> {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Ok(())
    } else {
        Err(format!("unsupported URL scheme: {url}"))
    }
}

fn host_key(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn cookie_allowed_for_url(allowed_host: Option<&str>, target_url: &str) -> bool {
    let Some(base_host) = allowed_host.filter(|h| !h.is_empty()) else {
        return true;
    };
    let target_host = host_key(target_url);
    target_host == base_host || target_host.ends_with(&format!(".{base_host}"))
}

fn throttle_host(
    limiter: &Arc<Mutex<HashMap<String, Instant>>>,
    min_interval: Duration,
    url: &str,
) {
    if min_interval.is_zero() {
        return;
    }
    let key = host_key(url);
    let wait = {
        let mut map = limiter.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let scheduled = map
            .get(&key)
            .map(|last| (*last + min_interval).max(now))
            .unwrap_or(now);
        map.insert(key, scheduled);
        scheduled.checked_duration_since(now)
    };
    if let Some(d) = wait
        && !d.is_zero()
    {
        thread::sleep(d);
    }
}

fn execute_http(
    client: &Client,
    limiter: &Arc<Mutex<HashMap<String, Instant>>>,
    min_interval: Duration,
    req: HttpRequest,
) -> Result<HttpResponse, ExtError> {
    if let Err(msg) = validate_http_url(&req.url) {
        return Err(ExtError::network(msg));
    }
    let method = reqwest::Method::from_bytes(req.method.as_bytes())
        .map_err(|e| ExtError::network(format!("invalid HTTP method: {e}")))?;
    let idempotent = method == reqwest::Method::GET || method == reqwest::Method::HEAD;
    let max_retries = if idempotent { 2 } else { 0 };

    for attempt in 0..=max_retries {
        throttle_host(limiter, min_interval, &req.url);

        let mut builder = client.request(method.clone(), &req.url);
        if !req.headers.contains_key("Accept") {
            builder = builder.header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8",
            );
        }
        if !req.headers.contains_key("Accept-Language") {
            builder = builder.header("Accept-Language", "en-US,en;q=0.9,ar;q=0.8");
        }
        for (k, v) in &req.headers {
            builder = builder.header(k, v);
        }
        if let Some(ref body) = req.body {
            builder = builder.body(body.clone());
        }

        let response = match builder.send() {
            Ok(r) => r,
            Err(e) => {
                if attempt < max_retries && (e.is_timeout() || e.is_connect()) {
                    thread::sleep(Duration::from_millis(500 * (attempt as u64 + 1)));
                    continue;
                }
                return Err(ExtError::network(e.to_string()));
            }
        };

        let status = response.status().as_u16();
        if (status == 429 || status == 503) && attempt < max_retries {
            let retry_after_ms = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .map(|secs| secs.min(10) * 1000)
                .unwrap_or(1000 * (attempt as u64 + 1));
            thread::sleep(Duration::from_millis(retry_after_ms));
            continue;
        }

        let final_url = response.url().to_string();
        let mut headers = BTreeMap::new();
        for (k, v) in response.headers() {
            if let Ok(val) = v.to_str() {
                headers.insert(k.as_str().to_string(), val.to_string());
            }
        }
        let mut raw = Vec::new();
        response
            .take(MAX_HTTP_BODY_BYTES + 1)
            .read_to_end(&mut raw)
            .map_err(|e| ExtError::network(e.to_string()))?;
        if raw.len() as u64 > MAX_HTTP_BODY_BYTES {
            return Err(ExtError::network(format!(
                "HTTP response body exceeded {} byte limit",
                MAX_HTTP_BODY_BYTES
            )));
        }
        let body = String::from_utf8_lossy(&raw).into_owned();

        return Ok(HttpResponse {
            status,
            url: final_url,
            headers,
            body,
        });
    }

    Err(ExtError::network("HTTP request exhausted retries"))
}

fn read_guest_memory(
    caller: &mut Caller<'_, HostState>,
    ptr: i32,
    len: i32,
) -> Result<Vec<u8>, String> {
    if ptr < 0 || len < 0 {
        return Err("negative guest pointer or length".to_string());
    }
    if len == 0 {
        return Ok(Vec::new());
    }
    let len_usize = len as usize;
    if len_usize > MAX_GUEST_MSG_BYTES {
        return Err(format!("guest message length {len_usize} exceeds limit"));
    }
    let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else {
        return Err("missing guest memory export".to_string());
    };
    let start = ptr as usize;
    let end = start
        .checked_add(len_usize)
        .ok_or_else(|| "guest pointer overflow".to_string())?;
    if end > mem.data_size(&caller) {
        return Err("guest slice out of memory bounds".to_string());
    }
    let mut buf = vec![0u8; len_usize];
    mem.read(&caller, start, &mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn write_to_guest(caller: &mut Caller<'_, HostState>, bytes: &[u8]) -> i64 {
    if bytes.len() > MAX_GUEST_MSG_BYTES {
        return 0;
    }
    let Some(wasmi::Extern::Func(alloc_fn)) = caller.get_export("alloc") else {
        return 0;
    };
    let Ok(alloc) = alloc_fn.typed::<i32, i32>(&caller) else {
        return 0;
    };
    let len = bytes.len() as i32;
    let Ok(ptr) = alloc.call(&mut *caller, len) else {
        return 0;
    };
    if ptr < 0 {
        return 0;
    }
    let Some(wasmi::Extern::Memory(mem)) = caller.get_export("memory") else {
        return 0;
    };
    if mem.write(&mut *caller, ptr as usize, bytes).is_err() {
        return 0;
    }
    pack_ptr_len(ptr, len)
}

fn read_and_free_guest(
    store: &mut Store<HostState>,
    instance: &wasmi::Instance,
    packed: i64,
) -> Result<Vec<u8>, HostError> {
    let (ptr, len) = unpack_ptr_len(packed);
    if ptr < 0 || len < 0 {
        return Err(HostError::Abi("negative guest return pointer or length".to_string()));
    }
    if ptr == 0 || len == 0 {
        return Ok(Vec::new());
    }
    let len_usize = len as usize;
    if len_usize > MAX_GUEST_MSG_BYTES {
        return Err(HostError::Abi(format!(
            "guest return length {len_usize} exceeds limit"
        )));
    }
    let memory = instance
        .get_memory(&*store, "memory")
        .ok_or(HostError::MissingExport("memory"))?;
    let start = ptr as usize;
    let end = start
        .checked_add(len_usize)
        .ok_or_else(|| HostError::Abi("guest return pointer overflow".to_string()))?;
    if end > memory.data_size(&*store) {
        return Err(HostError::Abi("guest return slice out of bounds".to_string()));
    }
    let mut buf = vec![0u8; len_usize];
    memory
        .read(&*store, start, &mut buf)
        .map_err(|e| wasmi::Error::new(e.to_string()))?;
    if let Ok(dealloc) = instance.get_typed_func::<(i32, i32), ()>(&*store, "dealloc") {
        let _ = dealloc.call(store, (ptr, len));
    }
    Ok(buf)
}

fn validate_extension_id(id: &str) -> Result<(), HostError> {
    if id.is_empty()
        || id.len() > 128
        || id.contains("..")
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(HostError::Policy(format!("unsafe extension id: {id}")));
    }
    Ok(())
}

/// Manages local installation and updates from a GitHub `repo/index.min.json`.
pub struct RepoManager {
    http: Client,
    install_dir: PathBuf,
}

impl RepoManager {
    pub fn new(install_dir: impl Into<PathBuf>) -> Result<Self, HostError> {
        let http = Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self {
            http,
            install_dir: install_dir.into(),
        })
    }

    pub fn fetch_index(&self, index_url: &str) -> Result<RepoIndex, HostError> {
        validate_http_url(index_url).map_err(HostError::Policy)?;
        let text = self.http.get(index_url).send()?.error_for_status()?.text()?;
        let index: RepoIndex = serde_json::from_str(&text)?;
        if index.schema_version != SUPPORTED_INDEX_SCHEMA_VERSION {
            return Err(HostError::Policy(format!(
                "unsupported repo index schema_version {} (expected {})",
                index.schema_version, SUPPORTED_INDEX_SCHEMA_VERSION
            )));
        }
        Ok(index)
    }

    pub fn install(
        &self,
        repo_base_url: &str,
        entry: &RepoExtensionEntry,
    ) -> Result<PathBuf, HostError> {
        validate_extension_id(&entry.id)?;
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HostError::Policy(format!(
                "extension {} has missing or invalid sha256 digest",
                entry.id
            )));
        }
        fs::create_dir_all(&self.install_dir)?;
        let wasm_url = format!(
            "{}/{}",
            repo_base_url.trim_end_matches('/'),
            entry.wasm_path.trim_start_matches('/')
        );
        validate_http_url(&wasm_url).map_err(HostError::Policy)?;
        let bytes = self.http.get(&wasm_url).send()?.error_for_status()?.bytes()?;

        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(&entry.sha256) {
            return Err(HostError::ChecksumMismatch {
                expected: entry.sha256.clone(),
                actual,
            });
        }

        let target = self.install_dir.join(format!("{}.wasm", entry.id));
        let tmp = self.install_dir.join(format!("{}.wasm.tmp", entry.id));
        fs::write(&tmp, &bytes)?;
        fs::rename(&tmp, &target)?;
        Ok(target)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}
