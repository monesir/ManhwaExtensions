use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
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

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new(
        setting("id", "tpl.madara"),
        setting("name", "Madara Template"),
        setting("lang", "en"),
        setting("base_url", "https://example.invalid"),
    );
    cfg.manga_sub_string = setting("manga_sub_string", "manga");
    cfg.chapter_mode = match setting("chapter_mode", "manga_ajax").as_str() {
        "admin_ajax" => MadaraChapterMode::AdminAjax,
        "manga_page" => MadaraChapterMode::MangaPage,
        _ => MadaraChapterMode::MangaAjax,
    };
    MadaraSource::new(cfg)
}

export_source!(build_source);
