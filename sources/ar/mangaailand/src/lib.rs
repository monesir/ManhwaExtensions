use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.mangaailand",
        "Manga Ai Land",
        "ar",
        "https://manga-ai-land.blogspot.com",
    );
    cfg.chapter_category = "فصل".to_string();
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
