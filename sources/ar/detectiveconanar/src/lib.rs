use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new(
        "ar.detectiveconanar",
        "Detective Conan Ar",
        "ar",
        "https://manga.detectiveconanar.com",
    );
    cfg.version_code = 3;
    cfg.chapter_mode = MadaraChapterMode::MangaAjax;
    MadaraSource::new(cfg)
}

export_source!(build_source);
