use std::path::Path;

use crate::IngestError;

pub fn available_space_for(folder: &Path) -> Result<u64, IngestError> {
    let existing = nearest_existing_folder(folder)
        .ok_or_else(|| IngestError::NoExistingFolder(folder.to_owned()))?;
    fs4::available_space(existing).map_err(|source| IngestError::FreeSpace {
        path: existing.to_owned(),
        source,
    })
}

fn nearest_existing_folder(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|ancestor| ancestor.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_not_yet_created_is_measured_where_it_will_be_created() {
        let root = tempfile::tempdir().unwrap();
        let wanted = root.path().join("match day/cards");

        assert_eq!(nearest_existing_folder(&wanted), Some(root.path()));
        assert!(available_space_for(&wanted).unwrap() > 0);
    }

    #[test]
    fn a_relative_path_with_nothing_existing_on_the_way_has_no_free_space() {
        assert!(matches!(
            available_space_for(Path::new("nowhere at all/photos")),
            Err(IngestError::NoExistingFolder(_))
        ));
    }
}
