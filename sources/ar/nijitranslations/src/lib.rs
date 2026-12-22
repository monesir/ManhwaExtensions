use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new(
        "ar.nijitranslations",
        "Niji Translations",
        "ar",
        "https://niji-translations.com",
    );
    cfg.version_code = 1;
    cfg.chapter_mode = MadaraChapterMode::AdminAjax;
    MadaraSource::new(cfg)
}

export_source!(build_source);
