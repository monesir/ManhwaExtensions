use manhwa_ext_multisrc::{MangaThemesiaConfig, MangaThemesiaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MangaThemesiaSource {
    let mut cfg = MangaThemesiaConfig::new(
        "ar.areamanga",
        "Area Manga",
        "ar",
        "https://ar.kenmanga.com",
    );
    cfg.version_code = 3;
    cfg.use_secure_chapter_ajax = true;
    MangaThemesiaSource::new(cfg)
}

export_source!(build_source);
