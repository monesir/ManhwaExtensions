use manhwa_ext_multisrc::{MadaraChapterMode, MadaraConfig, MadaraSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MadaraSource {
    let mut cfg = MadaraConfig::new("ar.mangalek", "Mangalek", "ar", "https://mangalik.net");
    cfg.version_code = 15;
    cfg.chapter_mode = MadaraChapterMode::MangaAjax;
    cfg.mirrors = vec![
        "https://lekmanga.online".to_string(),
        "https://like-manga.net".to_string(),
        "https://lekmanga.site".to_string(),
        "https://manga-leko.site".to_string(),
    ];
    MadaraSource::new(cfg)
}

export_source!(build_source);
