use manhwa_ext_multisrc::{IkenConfig, IkenSource};
use manhwa_ext_sdk::export_source;

pub fn build_source() -> IkenSource {
    let mut cfg = IkenConfig::new("en.vortexscans", "Vortex Scans", "en", "https://vortexscans.org");
    cfg.version_code = 62;
    cfg.hide_novels_listed_as_comics = true;
    IkenSource::new(cfg)
}

export_source!(build_source);
