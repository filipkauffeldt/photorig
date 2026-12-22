use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config_files;
use crate::metadata::FoldedGroup;

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SidebarLayout {
    pub(crate) open_groups: BTreeSet<FoldedGroup>,
}

#[derive(Default)]
pub(crate) struct SavedSidebarLayout {
    pub(crate) current: SidebarLayout,
    file: Option<PathBuf>,
}

impl SavedSidebarLayout {
    pub(crate) fn use_sidebar_layout_file(&mut self, file: PathBuf) {
        self.current = load_or_default(&file);
        self.file = Some(file);
    }

    pub(crate) fn toggle_group(&mut self, group: FoldedGroup) {
        let open_groups = &mut self.current.open_groups;
        if !open_groups.remove(&group) {
            open_groups.insert(group);
        }
        self.save_sidebar_layout();
    }

    fn save_sidebar_layout(&self) {
        let Some(file) = &self.file else {
            return;
        };
        if let Err(error) = save(file, &self.current) {
            eprintln!("sidebar layout: {}: {error}", file.display());
        }
    }
}

pub(crate) fn load_or_default(path: &Path) -> SidebarLayout {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|toml_text| toml::from_str(&toml_text).ok())
        .unwrap_or_default()
}

pub(crate) fn save(path: &Path, layout: &SidebarLayout) -> io::Result<()> {
    let toml_text = toml::to_string_pretty(layout).map_err(io::Error::other)?;
    config_files::replace_file(path, &toml_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_which_groups_were_open() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested/sidebar.toml");
        let layout = SidebarLayout {
            open_groups: BTreeSet::from([FoldedGroup::Location]),
        };

        save(&path, &layout).unwrap();

        assert_eq!(load_or_default(&path), layout);
    }

    #[test]
    fn saving_the_layout_leaves_no_part_file_behind() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sidebar.toml");

        save(&path, &SidebarLayout::default()).unwrap();

        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_save_leaves_the_previous_layout_intact() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sidebar.toml");
        let original = SidebarLayout {
            open_groups: BTreeSet::from([FoldedGroup::Location]),
        };
        save(&path, &original).unwrap();
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o555)).unwrap();

        let failure = save(&path, &SidebarLayout::default());

        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(failure.is_err());
        assert_eq!(load_or_default(&path), original);
    }
}
