use manhwa_ext_multisrc::{MmrCmsConfig, MmrCmsSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> MmrCmsSource {
    let mut cfg = MmrCmsConfig::new("ar.onma", "Onma", "ar", "https://www.onma.me");
    cfg.version_code = 1;
    cfg.listing_selector = "div.chapter-container, div.media".to_string();
    cfg.details_title_selector = ".panel-heading, .listmanga-header".to_string();
    MmrCmsSource::new(cfg)
}

export_source!(build_source);
