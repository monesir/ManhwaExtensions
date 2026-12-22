use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.xsanomanga",
        "XSano Manga",
        "ar",
        "https://www.xsano-manga.com",
    );
    cfg.supports_latest = false;
    cfg.details_selector = "main".to_string();
    cfg.details_genres_selector = "dl a[rel=tag], a[rel=tag]".to_string();
    cfg.page_list_selector = "#reader div.separator, div.check-box div.separator".to_string();
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
