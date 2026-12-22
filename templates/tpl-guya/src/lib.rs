use manhwa_ext_multisrc::{GuyaConfig, GuyaSource};
use manhwa_ext_sdk::export_source;

fn setting(key: &str, default: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        use manhwa_ext_sdk::HttpClient;
        return manhwa_ext_sdk::http::WasmHttpClient
            .get_setting(key)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| default.to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        default.to_string()
    }
}

pub fn build_source() -> GuyaSource {
    let cfg = GuyaConfig::new(
        setting("id", "tpl.guya"),
        setting("name", "Guya Template"),
        setting("lang", "en"),
        setting("base_url", "https://example.invalid"),
    );
    GuyaSource::new(cfg)
}

export_source!(build_source);
