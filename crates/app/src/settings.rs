use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) code_replacement_files: Vec<PathBuf>,
    pub(crate) metadata_template: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SettingsError {
    #[error("could not read {path}: {source}")]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid settings {path}: {source}")]
    Invalid {
        path: PathBuf,
        source: toml::de::Error,
    },
}

pub(crate) fn default_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("culling-experiment/settings.toml"))
}

pub(crate) fn load(path: &Path) -> Result<Settings, SettingsError> {
    let toml_text = match std::fs::read_to_string(path) {
        Ok(toml_text) => toml_text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Settings::default()),
        Err(source) => {
            return Err(SettingsError::Unreadable {
                path: path.to_owned(),
                source,
            });
        }
    };
    toml::from_str(&toml_text).map_err(|source| SettingsError::Invalid {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_metadata_keys_and_ignores_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(
            &path,
            "theme = \"dark\"\ncode_replacement_files = [\"/codes.txt\"]\n",
        )
        .unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.code_replacement_files,
            [PathBuf::from("/codes.txt")]
        );
        assert_eq!(settings.metadata_template, None);
    }
}
