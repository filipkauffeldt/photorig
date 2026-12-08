use std::path::{Path, PathBuf};

const RAW_EXTENSIONS: [&str; 25] = [
    "3fr", "arw", "cr2", "cr3", "crw", "dng", "erf", "fff", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const EMBEDDED_EXTENSIONS: [&str; 2] = ["jpg", "jpeg"];

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_raw_path(path: &Path) -> bool {
    RAW_EXTENSIONS.contains(&extension_of(path).as_str())
}

pub fn is_jpeg_path(path: &Path) -> bool {
    EMBEDDED_EXTENSIONS.contains(&extension_of(path).as_str())
}

pub fn is_xmp_path(path: &Path) -> bool {
    extension_of(path) == "xmp"
}

const SIDECAR_EXTENSION: &str = "xmp";
const UPPERCASE_SIDECAR_EXTENSION: &str = "XMP";

pub fn sidecar_path_for(path: &Path) -> PathBuf {
    let sidecar = path.with_extension(SIDECAR_EXTENSION);
    let uppercase = path.with_extension(UPPERCASE_SIDECAR_EXTENSION);
    match (sidecar.is_file(), uppercase.is_file()) {
        (true, true) => spelled_as_on_disk(sidecar),
        (false, true) => uppercase,
        (_, false) => sidecar,
    }
}

fn spelled_as_on_disk(path: PathBuf) -> PathBuf {
    let Ok(resolved) = photorig_core::path::canonicalize(&path) else {
        return path;
    };
    match resolved.file_name() {
        Some(name_on_disk) if is_same_name_in_another_case(&path, name_on_disk) => {
            path.with_file_name(name_on_disk)
        }
        _ => path,
    }
}

fn is_same_name_in_another_case(path: &Path, name_on_disk: &std::ffi::OsStr) -> bool {
    let is_symlink = path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_symlink());
    path.file_name()
        .is_some_and(|asked_name| asked_name.eq_ignore_ascii_case(name_on_disk))
        && !is_symlink
}

pub fn metadata_target(path: &Path) -> MetadataTarget {
    if is_jpeg_path(path) || is_xmp_path(path) {
        MetadataTarget::Embedded
    } else {
        MetadataTarget::Sidecar(sidecar_path_for(path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataTarget {
    Sidecar(PathBuf),
    Embedded,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_path_replaces_the_extension() {
        assert_eq!(
            sidecar_path_for(Path::new("/cards/_DSC8330.NEF")),
            Path::new("/cards/_DSC8330.xmp")
        );
    }

    #[test]
    fn an_existing_uppercase_sidecar_is_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("ND5_0836.NEF");
        std::fs::write(folder.path().join("ND5_0836.XMP"), "<x:xmpmeta/>").unwrap();

        assert_eq!(sidecar_path_for(&raw), folder.path().join("ND5_0836.XMP"));
    }

    #[test]
    fn without_a_sidecar_a_new_one_is_lowercase() {
        let folder = tempfile::tempdir().unwrap();

        assert_eq!(
            sidecar_path_for(&folder.path().join("ND5_0836.NEF")),
            folder.path().join("ND5_0836.xmp")
        );
    }

    #[test]
    fn raws_use_a_sidecar_and_jpegs_embed() {
        assert_eq!(
            metadata_target(Path::new("/a/b/c.NEF")),
            MetadataTarget::Sidecar(PathBuf::from("/a/b/c.xmp"))
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.JPG")),
            MetadataTarget::Embedded
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.xmp")),
            MetadataTarget::Embedded
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.tiff")),
            MetadataTarget::Sidecar(PathBuf::from("/a/b/c.xmp"))
        );
    }
}
