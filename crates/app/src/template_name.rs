use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

static REMEMBERED_NAMES: LazyLock<Mutex<HashMap<PathBuf, RememberedName>>> =
    LazyLock::new(Mutex::default);

struct RememberedName {
    modified: Option<SystemTime>,
    name: String,
}

pub(crate) fn template_name(path: &Path) -> String {
    let modified = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let Ok(mut remembered) = REMEMBERED_NAMES.lock() else {
        return name_from_file(path);
    };
    if let Some(known) = remembered
        .get(path)
        .filter(|known| known.modified == modified)
    {
        return known.name.clone();
    }
    let name = name_from_file(path);
    remembered.insert(
        path.to_owned(),
        RememberedName {
            modified,
            name: name.clone(),
        },
    );
    name
}

fn name_from_file(path: &Path) -> String {
    let own_name = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| own_name_in_toml(&text));
    own_name.unwrap_or_else(|| file_stem(path))
}

fn own_name_in_toml(text: &str) -> Option<String> {
    let document: toml::Table = toml::from_str(text).ok()?;
    let name = document.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_with_a_name_shows_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("match-day.toml");
        std::fs::write(&path, "name = \"Degerfors match\"\n").unwrap();

        assert_eq!(template_name(&path), "Degerfors match");
    }

    #[test]
    fn a_template_without_a_name_shows_its_file_stem() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("match-day.toml");
        std::fs::write(&path, "rating = 3\n").unwrap();

        assert_eq!(template_name(&path), "match-day");
    }

    #[test]
    fn a_photo_mechanic_template_shows_its_file_stem_without_the_extension() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Agency.xmp");
        std::fs::write(&path, "<x:xmpmeta/>").unwrap();

        assert_eq!(template_name(&path), "Agency");
    }

    #[test]
    fn a_missing_file_still_shows_its_file_stem() {
        assert_eq!(template_name(Path::new("/nowhere/old.toml")), "old");
    }

    #[test]
    fn an_edited_template_shows_its_new_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("t.toml");
        std::fs::write(&path, "name = \"First\"\n").unwrap();
        assert_eq!(template_name(&path), "First");

        std::fs::write(&path, "name = \"Second, longer\"\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();

        assert_eq!(template_name(&path), "Second, longer");
    }
}
