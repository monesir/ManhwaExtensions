use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let mut cfg = ZeistMangaConfig::new(
        "ar.murim",
        "Murim",
        "ar",
        "https://murim-manga.blogspot.com",
    );
    cfg.version_code = 2;
    cfg.supports_latest = false;
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
