//! Against real camera files. Skipped when the samples are not on this machine; point
//! `CULL_SAMPLES` somewhere else to run them over other bodies' files.

use std::path::PathBuf;

use cull_preview::{NefFile, NefInfo, PreviewFormat, SCREEN_EDGE, THUMBNAIL_EDGE};

fn samples() -> Vec<PathBuf> {
    let dir = std::env::var_os("CULL_SAMPLES")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("ee-samples").join("nef"))
        });
    let mut files: Vec<PathBuf> = dir
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("nef")))
        .collect();
    files.sort();
    if files.is_empty() {
        eprintln!("no sample NEFs; skipping");
    }
    files
}

#[test]
fn every_sample_has_facts_and_previews() {
    for path in samples() {
        let data = std::fs::read(&path).unwrap();
        let info = NefInfo::from_bytes(&data).unwrap();
        let name = path.display();
        assert!(info.capture_time.is_some(), "{name}");
        assert!(info.camera.model.is_some(), "{name}");
        assert!(info.camera.serial.is_some(), "{name}");

        let full = info.full_jpeg().unwrap();
        assert!(full.long_edge() > 4000, "{name}: {full:?}");
        let small = info.preview_for(THUMBNAIL_EDGE).unwrap();
        assert_eq!(small.format, PreviewFormat::Jpeg, "{name}");
        assert!(small.long_edge() < 1000, "{name}: {small:?}");
        for p in info
            .previews
            .iter()
            .filter(|p| p.format == PreviewFormat::Jpeg)
        {
            let jpeg = p.slice(&data).unwrap();
            assert!(jpeg.starts_with(&[0xFF, 0xD8]) && jpeg.ends_with(&[0xFF, 0xD9]));
        }

        let mut nef = NefFile::open(&path).unwrap();
        assert_eq!(nef.info, info, "{name}");
        for edge in [THUMBNAIL_EDGE, SCREEN_EDGE] {
            let img = nef.render(edge).unwrap();
            assert_eq!(img.width.max(img.height), edge, "{name}");
            let upright_portrait = info.orientation.swaps_dimensions();
            assert_eq!(img.height > img.width, upright_portrait, "{name}");
        }
    }
}
