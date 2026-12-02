use std::path::{Path, PathBuf};

use cull_preview::{NefFile, NefInfo, PreviewFormat, SCREEN_EDGE, THUMBNAIL_EDGE};

fn sample_directory() -> Option<PathBuf> {
    std::env::var_os("CULL_SAMPLES")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join("ee-samples").join("nef"))
        })
}

fn is_nef(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"))
}

fn sample_nef_paths() -> Vec<PathBuf> {
    let mut nef_paths: Vec<PathBuf> = sample_directory()
        .and_then(|directory| std::fs::read_dir(directory).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|directory_entry| directory_entry.path())
        .filter(|path| is_nef(path))
        .collect();
    nef_paths.sort();
    if nef_paths.is_empty() {
        eprintln!("no sample NEFs; skipping");
    }
    nef_paths
}

#[test]
fn reads_header_facts_and_previews_from_every_sample() {
    for path in sample_nef_paths() {
        let file_bytes = std::fs::read(&path).unwrap();
        let info = NefInfo::from_bytes(&file_bytes).unwrap();
        let name = path.display();
        assert!(info.capture_time.is_some(), "{name}");
        assert!(info.camera.model.is_some(), "{name}");
        assert!(info.camera.serial.is_some(), "{name}");
        assert!(info.lens.is_some(), "{name}");

        let full_jpeg = info.full_jpeg().unwrap();
        assert!(full_jpeg.long_edge() > 4000, "{name}: {full_jpeg:?}");
        let thumbnail = info.preview_for(THUMBNAIL_EDGE).unwrap();
        assert_eq!(thumbnail.format, PreviewFormat::Jpeg, "{name}");
        assert!(thumbnail.long_edge() < 1000, "{name}: {thumbnail:?}");
        for preview in &info.previews {
            if preview.format == PreviewFormat::Jpeg {
                let jpeg = preview.slice(&file_bytes).unwrap();
                assert!(jpeg.starts_with(&[0xFF, 0xD8]) && jpeg.ends_with(&[0xFF, 0xD9]));
            }
        }

        let mut nef_file = NefFile::open(&path).unwrap();
        assert_eq!(nef_file.info, info, "{name}");
        for long_edge in [THUMBNAIL_EDGE, SCREEN_EDGE] {
            let rendered = nef_file.render(long_edge).unwrap();
            assert_eq!(rendered.width.max(rendered.height), long_edge, "{name}");
            let is_portrait = info.orientation.swaps_dimensions();
            assert_eq!(rendered.height > rendered.width, is_portrait, "{name}");
        }
    }
}
