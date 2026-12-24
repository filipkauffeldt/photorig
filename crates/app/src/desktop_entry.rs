use photorig_core::Channel;

pub(crate) fn match_windows_to_the_desktop_entry() {
    rune::set_app_id(Channel::CURRENT.app_id());
}

#[cfg(test)]
mod tests {
    use photorig_core::Channel;

    const MANIFEST: &str = include_str!("../Cargo.toml");
    const PACKAGED: [(Channel, &str, &str); 2] = [
        (
            Channel::Release,
            include_str!("../../../packaging/channels/release.toml"),
            include_str!("../../../packaging/linux/photorig.desktop"),
        ),
        (
            Channel::Dev,
            include_str!("../../../packaging/channels/dev.toml"),
            include_str!("../../../packaging/linux/photorig-dev.desktop"),
        ),
    ];

    fn has_line(text: &str, wanted: &str) -> bool {
        text.lines().any(|line| line.trim() == wanted)
    }

    fn names_the_channel(manifest: &str, channel: Channel) -> bool {
        has_line(
            manifest,
            &format!("productName = \"{}\"", channel.app_name()),
        ) && has_line(manifest, &format!("identifier = \"{}\"", channel.app_id()))
    }

    #[test]
    fn each_packaged_channel_names_its_own_app_and_window_id() {
        for (channel, manifest, desktop_entry) in PACKAGED {
            let id = channel.app_id();
            assert!(names_the_channel(manifest, channel), "{id}");
            assert!(manifest.contains(&format!("/usr/share/applications/{id}.desktop")));
            assert!(has_line(desktop_entry, &format!("StartupWMClass={id}")));
        }
    }

    #[test]
    fn the_manifest_as_committed_describes_the_local_app() {
        assert!(names_the_channel(MANIFEST, Channel::Local));
    }
}
