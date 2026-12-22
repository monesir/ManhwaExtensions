use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.mangaspark", "MangaSpark", "ar", "https://sparkmanga.net");
    cfg.version_code = 9;
    cfg.chapter_mode = MadaraChapterMode::MangaAjax;
    cfg.page_img_selector = "div.wp-manga-chapter-img img, div.reading-content img".to_string();
    MadaraSource::new(cfg)
}

export_source!(build_source);
