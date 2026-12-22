use manhwa_ext_multisrc::{MangaThemesiaConfig, MangaThemesiaSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MangaThemesiaSource {
    let mut cfg = MangaThemesiaConfig::new("ar.hijala", "Hijala", "ar", "https://hijala.com");
    cfg.version_code = 4;
    MangaThemesiaSource::new(cfg)
}

export_source!(build_source);
