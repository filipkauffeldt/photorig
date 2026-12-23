use std::path::Path;

pub const VIDEO_EXTENSIONS: [&str; 11] = [
    "mov", "mp4", "m4v", "avi", "nev", "mts", "m2ts", "mxf", "crm", "r3d", "braw",
];

pub const HEIF_EXTENSIONS: [&str; 3] = ["heic", "heif", "hif"];

/// The pictures that are neither camera files nor JPEGs, which PhotoRig decodes itself.
pub const PICTURE_EXTENSIONS: [&str; 5] = ["tif", "tiff", "png", "psd", "psb"];

pub fn is_video_path(path: &Path) -> bool {
    has_one_of_the_extensions(path, &VIDEO_EXTENSIONS)
}

pub fn is_heif_path(path: &Path) -> bool {
    has_one_of_the_extensions(path, &HEIF_EXTENSIONS)
}

pub fn is_picture_path(path: &Path) -> bool {
    has_one_of_the_extensions(path, &PICTURE_EXTENSIONS)
}

fn has_one_of_the_extensions(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|extension| {
        extensions
            .iter()
            .any(|listed| extension.eq_ignore_ascii_case(listed))
    })
}
