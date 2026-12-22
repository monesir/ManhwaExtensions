use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.yokai",
        "Yokai",
        "ar",
        "https://yokai-team.blogspot.com",
    );
    cfg.version_code = 2;
    cfg.extra_chapter_link_selector = Some("div#download > div.index-list > a".to_string());
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
