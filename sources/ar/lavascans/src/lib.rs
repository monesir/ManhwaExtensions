use manhwa_ext_multisrc::{MangaThemesiaConfig, MangaThemesiaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MangaThemesiaSource {
    let mut cfg = MangaThemesiaConfig::new(
        "ar.lavascans",
        "Lava Scans",
        "ar",
        "https://lavascans.com",
    );
    cfg.version_code = 1;
    MangaThemesiaSource::new(cfg)
}

export_source!(build_source);
