use crate::http::HttpClient;
use crate::models::{ExtError, InvokeResult, SourceRequest, SourceResponse};
use crate::Source;

/// Pack `(ptr, len)` into a single `i64` for WASM ABI transport.
#[inline]
pub fn pack_ptr_len(ptr: i32, len: i32) -> i64 {
    ((ptr as u32 as u64) << 32 | (len as u32 as u64)) as i64
}

/// Unpack a packed `i64` back into `(ptr, len)`.
#[inline]
pub fn unpack_ptr_len(packed: i64) -> (i32, i32) {
    let bits = packed as u64;
    let ptr = (bits >> 32) as u32 as i32;
    let len = (bits & 0xFFFF_FFFF) as u32 as i32;
    (ptr, len)
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    pub fn host_http_request(ptr: i32, len: i32) -> i64;
    pub fn host_get_setting(ptr: i32, len: i32) -> i64;
    pub fn host_log(level: i32, ptr: i32, len: i32);
    pub fn host_now_ms() -> i64;
}

/// Allocate `len` bytes in guest linear memory and return the pointer.
pub fn guest_alloc(len: i32) -> i32 {
    let len = len.max(0) as usize;
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr as i32
}

/// Free a previously allocated buffer in guest linear memory.
///
/// # Safety
/// `ptr` and `len` must match an allocation created by `guest_alloc` or `leak_bytes`.
pub unsafe fn guest_dealloc(ptr: i32, len: i32) {
    if ptr == 0 || len <= 0 {
        return;
    }
    let len = len as usize;
    unsafe {
        let _ = Vec::from_raw_parts(ptr as *mut u8, len, len);
    }
}

/// Leak a `Vec<u8>` into WASM memory so the host can read it and later free it via `dealloc`.
pub fn leak_bytes(bytes: Vec<u8>) -> i64 {
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len() as i32;
    let ptr = Box::into_raw(boxed) as *mut u8 as i32;
    pack_ptr_len(ptr, len)
}

/// Take ownership of bytes written by the host into guest memory via `alloc`.
///
/// # Safety
/// `packed` must be a valid `(ptr, len)` allocated with `guest_alloc`.
pub unsafe fn take_guest_bytes(packed: i64) -> Vec<u8> {
    let (ptr, len) = unpack_ptr_len(packed);
    if ptr == 0 || len <= 0 {
        return Vec::new();
    }
    let len = len as usize;
    unsafe { Vec::from_raw_parts(ptr as *mut u8, len, len) }
}

/// Dispatch a `SourceRequest` against any `Source` implementation.
pub fn dispatch<S: Source, C: HttpClient>(
    source: &S,
    client: &C,
    request: SourceRequest,
) -> InvokeResult {
    let outcome: Result<SourceResponse, ExtError> = match request {
        SourceRequest::Popular { page } => source.popular(client, page).map(SourceResponse::Works),
        SourceRequest::Latest { page } => source.latest(client, page).map(SourceResponse::Works),
        SourceRequest::Search { query } => source.search(client, &query).map(SourceResponse::Works),
        SourceRequest::WorkDetails { work_url } => {
            source.work_details(client, &work_url).map(SourceResponse::Work)
        }
        SourceRequest::ChapterList { work_url } => source
            .chapter_list(client, &work_url)
            .map(SourceResponse::Chapters),
        SourceRequest::PageList { chapter_url } => source
            .page_list(client, &chapter_url)
            .map(SourceResponse::Pages),
        SourceRequest::FilterList => Ok(SourceResponse::Filters(source.filter_list())),
    };

    match outcome {
        Ok(data) => InvokeResult::Ok { data },
        Err(error) => InvokeResult::Err { error },
    }
}

/// Export a `Source` implementation as a standalone WASM extension module.
#[macro_export]
macro_rules! export_source {
    ($ctor:expr) => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn alloc(len: i32) -> i32 {
            $crate::abi::guest_alloc(len)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn dealloc(ptr: i32, len: i32) {
            unsafe { $crate::abi::guest_dealloc(ptr, len) }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn ext_manifest() -> i64 {
            let source = ($ctor)();
            let manifest = $crate::Source::manifest(&source);
            let bytes = $crate::serde_json::to_vec(&manifest).unwrap_or_default();
            $crate::abi::leak_bytes(bytes)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ext_invoke(ptr: i32, len: i32) -> i64 {
            let input = if ptr == 0 || len <= 0 {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) }
            };
            let source = ($ctor)();
            let client = $crate::http::WasmHttpClient;
            let result = match $crate::serde_json::from_slice::<$crate::models::SourceRequest>(input) {
                Ok(req) => $crate::abi::dispatch(&source, &client, req),
                Err(e) => $crate::models::InvokeResult::Err {
                    error: $crate::models::ExtError::new("invalid_request", e.to_string()),
                },
            };
            let bytes = $crate::serde_json::to_vec(&result).unwrap_or_default();
            $crate::abi::leak_bytes(bytes)
        }
    };
}
