use manhwa_ext_multisrc::{MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.hizomanga", "HizoManga", "ar", "https://hizomanga.net");
    cfg.version_code = 1;
    cfg.manga_sub_string = "serie".to_string();
    cfg.details_title_selector = "div.manga-title > h2, div.post-title h1".to_string();
    cfg.details_desc_selector = ".manga-excerpt .excerpt-content:not(:empty), div.summary__content".to_string();
    cfg.details_status_selector = ".manga-status, div.post-status div.summary-content".to_string();
    MadaraSource::new(cfg)
}

export_source!(build_source);
