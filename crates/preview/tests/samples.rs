use std::fs::File;
use std::path::{Path, PathBuf};

use photorig_core::Rating;
use photorig_preview::{
    CameraColorSpace, CaptureHeader, PreviewFormat, RawFile, RawInfo, SCREEN_EDGE, THUMBNAIL_EDGE,
};

fn sample_directory() -> Option<PathBuf> {
    std::env::var_os("PHOTORIG_SAMPLES").map(PathBuf::from)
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
        let info = RawInfo::from_bytes(&file_bytes).unwrap();
        let name = path.display();
        assert!(info.capture_time.is_some(), "{name}");
        assert!(info.camera.model.is_some(), "{name}");
        assert!(info.camera.serial.is_some(), "{name}");
        assert!(info.lens.is_some(), "{name}");

        let capture = CaptureHeader::from_reader(&mut File::open(&path).unwrap()).unwrap();
        assert_eq!(capture.capture_time, info.capture_time, "{name}");
        assert_eq!(capture.camera, info.camera, "{name}");
        assert_eq!(capture.orientation, info.orientation, "{name}");
        assert_eq!(capture.shooting, info.shooting, "{name}");
        assert_eq!(capture.in_camera_rating, info.in_camera_rating, "{name}");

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

        let mut nef_file = RawFile::open(&path).unwrap();
        assert_eq!(nef_file.info, info, "{name}");
        for long_edge in [THUMBNAIL_EDGE, SCREEN_EDGE] {
            let rendered = nef_file.render(long_edge).unwrap();
            assert_eq!(rendered.width.max(rendered.height), long_edge, "{name}");
            let is_portrait = info.orientation.swaps_dimensions();
            assert_eq!(rendered.height > rendered.width, is_portrait, "{name}");
        }
    }
}

const UNRATED_PROPERTY: &[u8] = b"<xmp:Rating>0</xmp:Rating>";
const THREE_STARS_PROPERTY: &[u8] = b"<xmp:Rating>3</xmp:Rating>";

fn with_the_camera_rating_patched_to_three_stars(mut file_bytes: Vec<u8>) -> Vec<u8> {
    let position = file_bytes
        .windows(UNRATED_PROPERTY.len())
        .position(|window| window == UNRATED_PROPERTY)
        .expect("the sample carries the unrated XMP property the camera writes");
    file_bytes[position..position + THREE_STARS_PROPERTY.len()]
        .copy_from_slice(THREE_STARS_PROPERTY);
    file_bytes
}

#[test]
fn samples_straight_from_the_camera_are_unrated() {
    for path in sample_nef_paths() {
        let info = RawInfo::from_bytes(&std::fs::read(&path).unwrap()).unwrap();

        assert_eq!(info.in_camera_rating, None, "{}", path.display());
    }
}

#[test]
fn a_sample_patched_to_carry_three_stars_reads_as_rated() {
    for path in sample_nef_paths() {
        let patched = with_the_camera_rating_patched_to_three_stars(std::fs::read(&path).unwrap());

        let from_bytes = RawInfo::from_bytes(&patched).unwrap();
        let from_reader = RawInfo::from_reader(&mut std::io::Cursor::new(&patched)).unwrap();

        assert_eq!(
            from_bytes.in_camera_rating,
            Some(Rating::new(3).unwrap()),
            "{}",
            path.display()
        );
        assert_eq!(from_reader, from_bytes, "{}", path.display());
    }
}

#[test]
fn every_sample_reports_its_exposure_a_named_lens_and_a_focal_length() {
    for path in sample_nef_paths() {
        let info = RawInfo::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let name = path.display();

        assert!(info.shooting.shutter_text().is_some(), "{name}");
        assert!(info.shooting.aperture_text().is_some(), "{name}");
        assert!(info.shooting.iso_text().is_some(), "{name}");
        assert!(info.shooting.focal_length_text().is_some(), "{name}");
        let lens = info.shooting.lens.as_deref().unwrap_or_default();
        assert!(lens.contains("Nikkor"), "{name}: {lens}");
        assert!(
            !lens.ends_with("mm f/2.8"),
            "{name}: the range text means the lens ID failed"
        );
    }
}

#[test]
fn at_least_three_in_four_samples_say_where_the_camera_focused() {
    let paths = sample_nef_paths();
    let focused = paths
        .iter()
        .filter_map(|path| RawInfo::from_bytes(&std::fs::read(path).unwrap()).ok())
        .filter_map(|info| info.focus.primary)
        .inspect(|area| {
            assert!((0.0..=1.0).contains(&area.center_x) && (0.0..=1.0).contains(&area.center_y));
            assert!(area.width > 0.0 && area.width < 0.5);
        })
        .count();

    assert!(paths.is_empty() || focused * 4 >= paths.len() * 3);
}

#[test]
fn every_sample_says_which_color_space_it_was_shot_in() {
    for path in sample_nef_paths() {
        let info = RawFile::open(&path).unwrap().info;

        assert!(
            matches!(
                info.color_space,
                Some(CameraColorSpace::Srgb | CameraColorSpace::AdobeRgb)
            ),
            "{}: {:?}",
            path.display(),
            info.color_space
        );
    }
}
