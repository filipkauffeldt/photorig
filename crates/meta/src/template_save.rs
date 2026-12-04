use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{MetaError, Result};
use crate::paths::is_xmp_path;
use crate::photomechanic::photomechanic_template_packet;
use crate::template::MetadataTemplate;

const NEW_TEMPLATE_EXTENSION: &str = "xmp";
const TOML_EXTENSION: &str = "toml";

pub fn template_save_path(chosen: &Path) -> PathBuf {
    let is_a_template_path = is_xmp_path(chosen)
        || chosen
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(TOML_EXTENSION));
    if is_a_template_path {
        return chosen.to_owned();
    }
    let mut with_extension = chosen.as_os_str().to_owned();
    with_extension.push(".");
    with_extension.push(NEW_TEMPLATE_EXTENSION);
    PathBuf::from(with_extension)
}

pub fn save_template(
    path: &Path,
    template: &MetadataTemplate,
    original_xmp: Option<&str>,
) -> Result<String> {
    let unwritable = |failure: MetaError| MetaError::TemplateUnwritable {
        path: path.display().to_string(),
        message: failure.to_string(),
    };
    let contents = match is_xmp_path(path) {
        true => photomechanic_template_packet(template, original_xmp),
        false => template.to_toml(),
    }
    .map_err(unwritable)?;
    replace_file_contents(path, &contents).map_err(|failure| unwritable(failure.into()))?;
    Ok(contents)
}

fn replace_file_contents(path: &Path, contents: &str) -> std::io::Result<()> {
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(folder)?;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut partial_name = target.file_name().unwrap_or_default().to_owned();
    partial_name.push(".part");
    let partial = target.with_file_name(partial_name);
    let mut file = std::fs::File::create(&partial)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&partial, &target)
}

#[cfg(test)]
mod tests {
    use cull_core::MetadataFields;

    use super::*;
    use crate::template::{FieldMode, load_template};

    fn sample() -> MetadataTemplate {
        MetadataTemplate::from_fields(
            &MetadataFields {
                city: Some("Exampleton".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        )
    }

    #[test]
    fn saves_the_format_the_extension_names_and_loads_it_back() {
        let folder = tempfile::tempdir().unwrap();
        for (name, marker) in [("a.xmp", "<x:xmpmeta"), ("b.TOML", "[[entry]]")] {
            let path = folder.path().join("templates").join(name);

            let written = save_template(&path, &sample(), None).unwrap();

            assert!(written.contains(marker), "{name}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
            assert_eq!(load_template(&path, FieldMode::Replace).unwrap(), sample());
        }
    }

    #[test]
    fn a_path_without_a_template_extension_becomes_an_xmp() {
        for (chosen, saved) in [
            ("/t/match", "/t/match.xmp"),
            ("/t/match.day", "/t/match.day.xmp"),
            ("/t/match.XMP", "/t/match.XMP"),
            ("/t/match.toml", "/t/match.toml"),
        ] {
            assert_eq!(template_save_path(Path::new(chosen)), PathBuf::from(saved));
        }
    }

    #[test]
    fn a_failed_save_names_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let occupied = folder.path().join("taken.toml");
        std::fs::create_dir(&occupied).unwrap();

        let failure = save_template(&occupied, &sample(), None).unwrap_err();

        assert!(failure.to_string().contains("taken.toml"));
    }
}
