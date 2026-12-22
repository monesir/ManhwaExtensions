use manhwa_ext_multisrc::{IkenConfig, IkenSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> IkenSource {
    let mut cfg = IkenConfig::new("ar.azora", "Azora", "ar", "https://azorafly.com");
    cfg.version_code = 46;
    IkenSource::new(cfg)
}

export_source!(build_source);
