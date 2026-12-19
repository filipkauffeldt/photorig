use chrono::NaiveDateTime;
use photorig_core::{ImageId, ImageRecord, ShootingData};
use photorig_preview::{FocusPoints, RawFile, RawInfo, jpeg_frame_size};

use crate::facts::{CaptureFacts, is_jpeg, jpeg_exif, read_jpeg_header};
use crate::inbox::Post;
use crate::latest_request_worker::LatestRequestWorker;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ShootingInfo {
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) camera_time: Option<NaiveDateTime>,
    pub(crate) camera: Option<String>,
    pub(crate) shooting: ShootingData,
    pub(crate) focus: FocusPoints,
}

pub(crate) struct ShootingInfoRequest {
    pub(crate) generation: u64,
    pub(crate) record: ImageRecord,
}

pub(crate) struct ShootingInfoRead {
    pub(crate) generation: u64,
    pub(crate) photo: ImageId,
    pub(crate) info: ShootingInfo,
    pub(crate) facts_when_asked: CaptureFacts,
    pub(crate) facts_read: CaptureFacts,
}

impl ShootingInfo {
    pub(crate) fn known_from(record: &ImageRecord) -> Self {
        Self {
            camera_time: record.capture_time,
            camera: record.camera.model.clone(),
            shooting: record.shooting.clone(),
            ..Self::default()
        }
    }
}

pub(crate) fn shooting_info_worker(
    post: Post<ShootingInfoRead>,
) -> LatestRequestWorker<ShootingInfoRequest> {
    LatestRequestWorker::new("shooting-info-read", move |request| {
        post.send(read_for_the_inspector(request));
    })
}

fn read_for_the_inspector(request: ShootingInfoRequest) -> ShootingInfoRead {
    let ShootingInfoRequest {
        generation,
        mut record,
    } = request;
    let facts_when_asked = CaptureFacts::taken_from(record.clone());
    let info = read_shooting_info(&mut record);
    ShootingInfoRead {
        generation,
        photo: record.id,
        info,
        facts_when_asked,
        facts_read: CaptureFacts::taken_from(record),
    }
}

pub(crate) fn read_shooting_info(record: &mut ImageRecord) -> ShootingInfo {
    match is_jpeg(&record.path) {
        true => read_jpeg_shooting_info(record),
        false => read_raw_shooting_info(record),
    }
}

fn read_raw_shooting_info(record: &mut ImageRecord) -> ShootingInfo {
    let Ok(raw) = RawFile::open(&record.path) else {
        return ShootingInfo::default();
    };
    record.capture_time = corrected_or_camera_time(&record.path, raw.info.capture_time);
    record.camera = raw.info.camera.clone();
    record.shooting = raw.info.shooting.clone();
    describe(&raw.info, raw_picture_size(&raw.info))
}

fn read_jpeg_shooting_info(record: &mut ImageRecord) -> ShootingInfo {
    let Some(header) = read_jpeg_header(&record.path) else {
        return ShootingInfo::default();
    };
    let Some(info) = jpeg_exif(&header) else {
        return ShootingInfo {
            size: jpeg_frame_size(&header),
            ..ShootingInfo::default()
        };
    };
    record.shooting = info.shooting.clone();
    let size = jpeg_frame_size(&header).map(|stored| upright(stored, &info));
    describe(&info, size)
}

fn describe(info: &RawInfo, size: Option<(u32, u32)>) -> ShootingInfo {
    ShootingInfo {
        size,
        camera_time: info.capture_time,
        camera: info.camera.model.clone(),
        shooting: info.shooting.clone(),
        focus: info.focus.clone(),
    }
}

fn corrected_or_camera_time(
    raw: &std::path::Path,
    camera_time: Option<NaiveDateTime>,
) -> Option<NaiveDateTime> {
    photorig_meta::sidecar_capture_time(raw).or(camera_time)
}

pub(crate) fn taken_text(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%d %H:%M:%S%.f").to_string()
}

pub(crate) fn camera_clock_note(
    shown: Option<NaiveDateTime>,
    camera: Option<NaiveDateTime>,
) -> Option<String> {
    let (shown, camera) = (shown?, camera?);
    if shown == camera {
        return None;
    }
    let clock = match shown.date() == camera.date() {
        true => camera.format("%H:%M:%S"),
        false => camera.format("%Y-%m-%d %H:%M:%S"),
    };
    Some(format!("camera {clock}"))
}

fn raw_picture_size(info: &RawInfo) -> Option<(u32, u32)> {
    info.pixel_size.map(|stored| upright(stored, info))
}

fn upright((width, height): (u32, u32), info: &RawInfo) -> (u32, u32) {
    match info.orientation.swaps_dimensions() {
        true => (height, width),
        false => (width, height),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_preview::RgbaImage;

    use super::*;
    use crate::state::tests::record_named;

    const EXPOSURE_TIME: u16 = 0x829A;
    const F_NUMBER: u16 = 0x829D;
    const ISO: u16 = 0x8827;
    const EXPOSURE_BIAS: u16 = 0x9204;
    const FOCAL_LENGTH: u16 = 0x920A;
    const LENS_MODEL: u16 = 0xA434;
    const EXIF_IFD: u16 = 0x8769;
    const ORIENTATION: u16 = 0x0112;
    const JPEG_OFFSET: u16 = 0x0201;
    const JPEG_LENGTH: u16 = 0x0202;

    fn exif_tiff_with_exposure(orientation: u16) -> Vec<u8> {
        let lens = b"NIKKOR Z 24-70mm f/2.8 S\0";
        let exif_entries = 6u32;
        let main_ifd_length = 2 + 2 * 12 + 4;
        let exif_ifd_start = 8 + main_ifd_length;
        let exif_ifd_length = 2 + exif_entries * 12 + 4;
        let values_start = exif_ifd_start + exif_ifd_length;
        let rationals: [(u16, u16, u32, [u32; 2]); 4] = [
            (EXPOSURE_TIME, 5, 1, [1, 500]),
            (F_NUMBER, 5, 1, [4, 1]),
            (EXPOSURE_BIAS, 10, 1, [(-1i32) as u32, 3]),
            (FOCAL_LENGTH, 5, 1, [35, 1]),
        ];
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend(2u16.to_le_bytes());
        for (tag, kind, count, value) in [
            (ORIENTATION, 3u16, 1u32, u32::from(orientation)),
            (EXIF_IFD, 4, 1, exif_ifd_start),
        ] {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend([0; 4]);
        tiff.extend((exif_entries as u16).to_le_bytes());
        let mut entry = |tag: u16, kind: u16, count: u32, value: u32| {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        };
        for (position, (tag, kind, count, _)) in rationals.iter().enumerate() {
            entry(*tag, *kind, *count, values_start + position as u32 * 8);
        }
        entry(ISO, 3, 1, 1600);
        entry(
            LENS_MODEL,
            2,
            lens.len() as u32,
            values_start + rationals.len() as u32 * 8,
        );
        tiff.extend([0; 4]);
        for (_, _, _, [numerator, denominator]) in rationals {
            tiff.extend(numerator.to_le_bytes());
            tiff.extend(denominator.to_le_bytes());
        }
        tiff.extend(lens);
        tiff
    }

    pub(crate) fn jpeg_with_exposure(orientation: u16) -> Vec<u8> {
        let grey = RgbaImage {
            width: 48,
            height: 32,
            pixels: [90, 90, 90, 255].repeat(48 * 32),
        };
        let jpeg = photorig_preview::encode_jpeg(&grey, 80).unwrap();
        let tiff = exif_tiff_with_exposure(orientation);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend([0xFF, 0xE1]);
        with_exif.extend((tiff.len() as u16 + 8).to_be_bytes());
        with_exif.extend(b"Exif\0\0");
        with_exif.extend(tiff);
        with_exif.extend(&jpeg[2..]);
        with_exif
    }

    fn record_of_jpeg(bytes: &[u8]) -> (tempfile::TempDir, ImageRecord) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, bytes).unwrap();
        let mut record = record_named("a");
        record.path = path;
        (folder, record)
    }

    #[test]
    fn a_jpeg_shows_its_exposure_focal_length_and_lens() {
        let (_folder, mut record) = record_of_jpeg(&jpeg_with_exposure(1));

        let info = read_shooting_info(&mut record);

        assert_eq!(
            info.shooting.exposure_summary(),
            "1/500  f/4  ISO 1600  \u{2212}0.3"
        );
        assert_eq!(info.shooting.focal_length_summary(), "35 mm");
        assert_eq!(
            info.shooting.lens.as_deref(),
            Some("NIKKOR Z 24-70mm f/2.8 S")
        );
        assert_eq!(info.size, Some((48, 32)));
        assert_eq!(record.shooting, info.shooting);
    }

    #[test]
    fn the_folder_scan_puts_the_exposure_on_the_record_for_templates() {
        let (_folder, mut record) = record_of_jpeg(&jpeg_with_exposure(1));

        crate::facts::read_capture_facts(&record.path).apply_to(&mut record);

        assert_eq!(record.shooting.iso, Some(1600));
        assert_eq!(record.shooting.shutter_text().as_deref(), Some("1/500"));
    }

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn a_photo_whose_time_was_corrected_notes_the_cameras_own_clock() {
        let note = camera_clock_note(
            Some(at("2026-12-01 18:27:40")),
            Some(at("2026-12-01 18:27:37")),
        );

        assert_eq!(note.as_deref(), Some("camera 18:27:37"));
    }

    #[test]
    fn a_correction_across_midnight_names_the_cameras_day() {
        let note = camera_clock_note(
            Some(at("2026-12-02 00:00:10")),
            Some(at("2026-12-01 23:59:50")),
        );

        assert_eq!(note.as_deref(), Some("camera 2026-12-01 23:59:50"));
    }

    #[test]
    fn an_uncorrected_photo_has_no_camera_note() {
        let same = Some(at("2026-12-01 18:27:37"));

        assert_eq!(camera_clock_note(same, same), None);
        assert_eq!(camera_clock_note(None, same), None);
        assert_eq!(camera_clock_note(same, None), None);
    }

    #[test]
    fn a_jpeg_without_exif_still_reports_its_size() {
        let grey = RgbaImage {
            width: 48,
            height: 32,
            pixels: [90, 90, 90, 255].repeat(48 * 32),
        };
        let (_folder, mut record) =
            record_of_jpeg(&photorig_preview::encode_jpeg(&grey, 80).unwrap());

        let info = read_shooting_info(&mut record);

        assert_eq!(info.size, Some((48, 32)));
    }

    #[test]
    fn a_portrait_jpeg_reports_its_upright_size() {
        let (_folder, mut record) = record_of_jpeg(&jpeg_with_exposure(6));

        let info = read_shooting_info(&mut record);

        assert_eq!(info.size, Some((32, 48)));
    }

    fn raw_with_a_jpeg_preview(orientation: u16) -> Vec<u8> {
        let grey = RgbaImage {
            width: 48,
            height: 32,
            pixels: [90, 90, 90, 255].repeat(48 * 32),
        };
        let jpeg = photorig_preview::encode_jpeg(&grey, 80).unwrap();
        let jpeg_start: u32 = 8 + 2 + 3 * 12 + 4;
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend(3u16.to_le_bytes());
        for (tag, kind, value) in [
            (ORIENTATION, 3u16, u32::from(orientation)),
            (JPEG_OFFSET, 4, jpeg_start),
            (JPEG_LENGTH, 4, jpeg.len() as u32),
        ] {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(1u32.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend([0; 4]);
        tiff.extend(jpeg);
        tiff
    }

    #[test]
    fn a_portrait_sony_raw_reports_the_upright_size_of_its_preview() {
        let folder = tempfile::tempdir().unwrap();
        let mut record = record_named("a");
        record.path = folder.path().join("a.ARW");
        std::fs::write(&record.path, raw_with_a_jpeg_preview(6)).unwrap();

        let info = read_shooting_info(&mut record);

        assert_eq!(info.size, Some((32, 48)));
    }

    #[test]
    fn a_jpeg_without_exif_shows_nothing() {
        let (_folder, mut record) = record_of_jpeg(b"\xFF\xD8\xFF\xD9");

        assert_eq!(read_shooting_info(&mut record), ShootingInfo::default());
    }

    #[test]
    fn a_file_that_is_not_a_raw_file_shows_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut record = record_named("a");
        record.path = folder.path().join("a.NEF");
        std::fs::write(&record.path, b"not a raw file").unwrap();

        assert_eq!(read_shooting_info(&mut record), ShootingInfo::default());
    }
}
