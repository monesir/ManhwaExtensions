use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.comicverse",
        "Comic Verse",
        "ar",
        "https://arcomixverse.blogspot.com",
    );
    cfg.version_code = 4;
    cfg.popular_selector = "div.PopularPosts figure".to_string();
    cfg.details_genres_selector = ".cv-genres-above-story > a[rel=tag], a[rel=tag]".to_string();
    cfg.chapter_label_selector = Some(("[data-label]".to_string(), "data-label".to_string()));
    cfg.page_list_selector = "#cvOriginal, div.check-box div.separator".to_string();
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
