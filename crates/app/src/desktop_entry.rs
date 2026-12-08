const APP_ID: &str = "app.photorig.PhotoRig";

pub(crate) fn match_windows_to_the_desktop_entry() {
    rune::set_app_id(APP_ID);
}

#[cfg(test)]
mod tests {
    use super::APP_ID;

    const DESKTOP_ENTRY: &str = include_str!("../../../packaging/linux/photorig.desktop");
    const MANIFEST: &str = include_str!("../Cargo.toml");

    fn has_line(text: &str, wanted: &str) -> bool {
        text.lines().any(|line| line.trim() == wanted)
    }

    #[test]
    fn the_desktop_entry_names_the_window_app_id() {
        assert!(has_line(DESKTOP_ENTRY, &format!("StartupWMClass={APP_ID}")));
    }

    #[test]
    fn the_packages_use_the_window_app_id() {
        assert!(has_line(MANIFEST, &format!("identifier = \"{APP_ID}\"")));
        assert!(MANIFEST.contains(&format!("/usr/share/applications/{APP_ID}.desktop")));
    }
}
