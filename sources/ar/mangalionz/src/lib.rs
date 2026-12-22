use manhwa_ext_multisrc::{MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.mangalionz", "MangaLionz", "ar", "https://manga-lionz.org");
    cfg.version_code = 5;
    MadaraSource::new(cfg)
}

export_source!(build_source);
