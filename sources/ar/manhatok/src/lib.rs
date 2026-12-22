use manhwa_ext_multisrc::{ZeistMangaConfig, ZeistMangaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> ZeistMangaSource {
    let cfg = ZeistMangaConfig::new(
        "ar.manhatok",
        "Manhatok",
        "ar",
        "https://manhatok.blogspot.com",
    );
    ZeistMangaSource::new(cfg)
}

export_source!(build_source);
