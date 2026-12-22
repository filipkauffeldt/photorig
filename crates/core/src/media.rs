use std::path::Path;

pub const VIDEO_EXTENSIONS: [&str; 11] = [
    "mov", "mp4", "m4v", "avi", "nev", "mts", "m2ts", "mxf", "crm", "r3d", "braw",
];

pub fn is_video_path(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        VIDEO_EXTENSIONS
            .iter()
            .any(|video| extension.eq_ignore_ascii_case(video))
    })
}
