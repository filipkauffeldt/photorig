use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::metadata::FoldedGroup;

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SidebarLayout {
    pub(crate) open_groups: BTreeSet<FoldedGroup>,
}

pub(crate) fn default_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("culling-experiment/sidebar.toml"))
}

pub(crate) fn load_or_default(path: &Path) -> SidebarLayout {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|toml_text| toml::from_str(&toml_text).ok())
        .unwrap_or_default()
}

pub(crate) fn save(path: &Path, layout: &SidebarLayout) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let toml_text = toml::to_string_pretty(layout).map_err(io::Error::other)?;
    std::fs::write(path, toml_text)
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
}
