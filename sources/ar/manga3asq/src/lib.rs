use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.manga3asq", "3asq", "ar", "https://3asq.online");
    cfg.version_code = 5;
    cfg.chapter_mode = MadaraChapterMode::MangaAjax;
    cfg.archive_url_selector = "div.post-title a:not([target]), h3 a".to_string();
    MadaraSource::new(cfg)
}

export_source!(build_source);
