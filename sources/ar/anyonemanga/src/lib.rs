use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.anyonemanga", "Anyone Manga", "ar", "https://anyonemanga.com");
    cfg.version_code = 1;
    cfg.chapter_mode = MadaraChapterMode::MangaAjax;
    cfg.archive_selector = ".am-manga-card, div.page-item-detail".to_string();
    cfg.archive_url_selector = ".am-manga-card__title a, div.post-title a".to_string();
    cfg.details_title_selector = ".am-manga-hero__title, div.post-title h1".to_string();
    cfg.details_desc_selector = ".am-manga-summary__text, div.summary__content".to_string();
    cfg.details_thumb_selector = ".am-manga-hero__cover img, div.summary_image img".to_string();
    cfg.details_genre_selector = ".am-genres-wrap a, div.genres-content a".to_string();
    MadaraSource::new(cfg)
}

export_source!(build_source);
