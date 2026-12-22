use manhwa_ext_multisrc::{IkenConfig, IkenSource};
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

pub fn build_source() -> IkenSource {
    let mut cfg = IkenConfig::new(
        setting("id", "tpl.iken"),
        setting("name", "Iken Template"),
        setting("lang", "en"),
        setting("base_url", "https://example.invalid"),
    );
    let api = setting("api_url", "");
    if !api.is_empty() {
        cfg.api_url = Some(api);
    }
    IkenSource::new(cfg)
}

export_source!(build_source);
