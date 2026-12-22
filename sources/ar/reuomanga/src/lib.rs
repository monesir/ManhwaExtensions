use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.reuomanga",
        "REUO MANGA",
        "ar",
        "https://mgadoji.blogspot.com",
    );
    cfg.supports_latest = false;
    cfg.details_title_selector = "#post-title, h1".to_string();
    cfg.details_desc_selector = "#syn_bod, #synopsis".to_string();
    cfg.details_thumb_selector = "[data-separator] img, img".to_string();
    cfg.chapter_label_selector = Some((".chapter_get".to_string(), "data-labelchapter".to_string()));
    cfg.page_list_selector = "div.i_img, div.check-box div.separator".to_string();
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
