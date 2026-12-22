use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.mangalink", "Mangalink", "ar", "https://link-manga.net");
    cfg.version_code = 5;
    cfg.chapter_mode = MadaraChapterMode::MangaPage;
    MadaraSource::new(cfg)
}

export_source!(build_source);
