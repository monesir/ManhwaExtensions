use manhwa_ext_multisrc::{MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.mangastarz", "Manga Starz", "ar", "https://starzmanga.net");
    cfg.version_code = 11;
    MadaraSource::new(cfg)
}

export_source!(build_source);
