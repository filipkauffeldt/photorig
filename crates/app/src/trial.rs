use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoupeFullResolution {
    EveryHeldPhoto,
    CurrentPhoto,
    OnlyWhenZoomed,
}

pub(crate) fn loupe_full_resolution() -> LoupeFullResolution {
    static CHOSEN: OnceLock<LoupeFullResolution> = OnceLock::new();
    *CHOSEN.get_or_init(|| match setting("CULL_TRIAL_LOUPE_FULL").as_deref() {
        Some("current") => LoupeFullResolution::CurrentPhoto,
        Some("zoomed") => LoupeFullResolution::OnlyWhenZoomed,
        _ => LoupeFullResolution::EveryHeldPhoto,
    })
}

pub(crate) fn retained_thumbnail_viewports() -> usize {
    static CHOSEN: OnceLock<usize> = OnceLock::new();
    *CHOSEN.get_or_init(|| number("CULL_TRIAL_THUMBNAIL_VIEWPORTS").unwrap_or(3))
}

pub(crate) fn thumbnail_workers() -> Option<usize> {
    static CHOSEN: OnceLock<Option<usize>> = OnceLock::new();
    *CHOSEN.get_or_init(|| number("CULL_TRIAL_THUMBNAIL_WORKERS"))
}

pub(crate) fn finer_thumbnail_edges() -> bool {
    static CHOSEN: OnceLock<bool> = OnceLock::new();
    *CHOSEN.get_or_init(|| setting("CULL_TRIAL_FINER_THUMBNAIL_EDGES").is_some())
}

pub(crate) fn histogram_from_the_shown_picture() -> bool {
    static CHOSEN: OnceLock<bool> = OnceLock::new();
    *CHOSEN.get_or_init(|| setting("CULL_TRIAL_HISTOGRAM_FROM_SHOWN").is_some())
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn number(name: &str) -> Option<usize> {
    setting(name)?.parse().ok()
}
