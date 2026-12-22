use crate::models::{ExtError, HttpRequest, HttpResponse};

/// Pluggable HTTP transport:
/// - Inside `.wasm`: backed by the host's `host_http_request` import.
/// - Inside native `cargo test`: backed by a mock or native `reqwest` client.
pub trait HttpClient {
    fn execute(&self, request: HttpRequest) -> Result<HttpResponse, ExtError>;

    fn get(&self, url: &str) -> Result<HttpResponse, ExtError> {
        self.execute(HttpRequest::get(url))
    }

    fn get_setting(&self, _key: &str) -> Option<String> {
        None
    }

    fn log(&self, _level: u32, _message: &str) {}

    /// Current Unix epoch time in milliseconds (for parsing relative dates like "3 hours ago").
    fn now_ms(&self) -> i64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub struct WasmHttpClient;

#[cfg(target_arch = "wasm32")]
impl HttpClient for WasmHttpClient {
    fn execute(&self, request: HttpRequest) -> Result<HttpResponse, ExtError> {
        let payload = serde_json::to_vec(&request)
            .map_err(|e| ExtError::new("serialize_error", e.to_string()))?;

        let packed = unsafe {
            crate::abi::host_http_request(payload.as_ptr() as i32, payload.len() as i32)
        };
        let bytes = unsafe { crate::abi::take_guest_bytes(packed) };
        let result: Result<HttpResponse, ExtError> = serde_json::from_slice(&bytes)
            .map_err(|e| ExtError::new("host_decode_error", e.to_string()))?;
        result
    }

    fn get_setting(&self, key: &str) -> Option<String> {
        let packed =
            unsafe { crate::abi::host_get_setting(key.as_ptr() as i32, key.len() as i32) };
        if packed == 0 {
            return None;
        }
        let bytes = unsafe { crate::abi::take_guest_bytes(packed) };
        String::from_utf8(bytes).ok()
    }

    fn log(&self, level: u32, message: &str) {
        unsafe {
            crate::abi::host_log(level as i32, message.as_ptr() as i32, message.len() as i32);
        }
    }

    fn now_ms(&self) -> i64 {
        unsafe { crate::abi::host_now_ms() }
    }
}
