use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use photorig_core::{CameraInfo, ImageRecord, Orientation, ShootingData};
use photorig_preview::RawInfo;

const JPEG_HEADER_BYTES: u64 = 256 * 1024;
const SYNTHETIC_CAMERAS: [&str; 3] = ["NIKON Z 6", "NIKON D5", "NIKON D750"];

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CaptureFacts {
    pub(crate) capture_time: Option<NaiveDateTime>,
    pub(crate) camera: CameraInfo,
    pub(crate) orientation: Orientation,
    pub(crate) shooting: ShootingData,
}

impl CaptureFacts {
    pub(crate) fn taken_from(record: ImageRecord) -> Self {
        Self {
            capture_time: record.capture_time,
            camera: record.camera,
            orientation: record.orientation,
            shooting: record.shooting,
        }
    }

    pub(crate) fn apply_to(self, record: &mut ImageRecord) {
        record.capture_time = self.capture_time;
        record.camera = self.camera;
        record.orientation = self.orientation;
        record.shooting = self.shooting;
    }
}

pub(crate) fn read_capture_facts(path: &Path) -> CaptureFacts {
    let info = match is_jpeg(path) {
        true => read_jpeg_exif(path),
        false => read_raw_header(path),
    };
    let mut facts = info.map(facts_from).unwrap_or_default();
    if !is_jpeg(path)
        && let Some(shifted) = photorig_meta::sidecar_capture_time(path)
    {
        facts.capture_time = Some(shifted);
    }
    facts
}

pub(crate) fn synthetic_capture_facts(index: u32) -> CaptureFacts {
    let first_frame =
        NaiveDate::from_ymd_opt(2026, 12, 1).and_then(|day| day.and_hms_opt(14, 0, 0));
    CaptureFacts {
        capture_time: first_frame.map(|start| start + TimeDelta::seconds(i64::from(index) * 3)),
        camera: CameraInfo {
            model: Some(SYNTHETIC_CAMERAS[(index / 4 % 7) as usize % 3].into()),
            serial: None,
        },
        orientation: Orientation::Normal,
        shooting: ShootingData::default(),
    }
}

pub(crate) fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg")
    })
}

pub(crate) fn jpeg_exif(jpeg: &[u8]) -> Option<RawInfo> {
    RawInfo::from_bytes(exif_tiff_block(jpeg)?).ok()
}

fn facts_from(info: RawInfo) -> CaptureFacts {
    CaptureFacts {
        capture_time: info.capture_time,
        camera: info.camera,
        orientation: info.orientation,
        shooting: info.shooting,
    }
}

fn read_raw_header(path: &Path) -> Option<RawInfo> {
    let mut file = BufReader::new(File::open(path).ok()?);
    RawInfo::from_reader(&mut file).ok()
}

fn read_jpeg_exif(path: &Path) -> Option<RawInfo> {
    jpeg_exif(&read_jpeg_header(path)?)
}

pub(crate) fn read_jpeg_header(path: &Path) -> Option<Vec<u8>> {
    let mut header = Vec::new();
    File::open(path)
        .ok()?
        .take(JPEG_HEADER_BYTES)
        .read_to_end(&mut header)
        .ok()?;
    Some(header)
}

fn exif_tiff_block(jpeg: &[u8]) -> Option<&[u8]> {
    let mut position = 2;
    while jpeg.get(position) == Some(&0xff) {
        let marker = *jpeg.get(position + 1)?;
        if marker == 0xda {
            break;
        }
        let length_bytes = jpeg.get(position + 2..position + 4)?;
        let segment_length = usize::from(u16::from_be_bytes(length_bytes.try_into().ok()?));
        let payload = jpeg.get(position + 4..position + 2 + segment_length)?;
        if marker == 0xe1
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        position += 2 + segment_length;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use photorig_preview::RgbaImage;

    use super::*;

    const MAKE_TAG: u16 = 0x010F;
    const MODEL_TAG: u16 = 0x0110;
    const ORIENTATION_TAG: u16 = 0x0112;
    const CAPTURE_TIME_TAG: u16 = 0x9003;
    const XMP_PACKET_TAG: u16 = 0x02BC;

    pub(crate) fn jpeg_taken_with(model: &str, capture_time: &str, orientation: u16) -> Vec<u8> {
        let grey = RgbaImage {
            width: 48,
            height: 32,
            pixels: [90, 90, 90, 255].repeat(48 * 32),
        };
        let jpeg = photorig_preview::encode_jpeg(&grey, 80).unwrap();
        let tiff = exif_tiff(model, capture_time, orientation);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend([0xff, 0xe1]);
        with_exif.extend((tiff.len() as u16 + 8).to_be_bytes());
        with_exif.extend(b"Exif\0\0");
        with_exif.extend(tiff);
        with_exif.extend(&jpeg[2..]);
        with_exif
    }

    pub(crate) fn exif_tiff(model: &str, capture_time: &str, orientation: u16) -> Vec<u8> {
        exif_tiff_with_xmp_packet(None, model, capture_time, orientation, None)
    }

    pub(crate) fn nef_rated_in_camera(model: &str, capture_time: &str, stars: u8) -> Vec<u8> {
        let packet = format!(
            "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"><xmp:CreatorTool>NIKON Z 6 Ver.03.40</xmp:CreatorTool><xmp:Rating>{stars}</xmp:Rating> </rdf:Description></rdf:RDF></x:xmpmeta>"
        );
        exif_tiff_with_xmp_packet(
            Some("NIKON CORPORATION"),
            model,
            capture_time,
            1,
            Some(&packet),
        )
    }

    fn exif_tiff_with_xmp_packet(
        make: Option<&str>,
        model: &str,
        capture_time: &str,
        orientation: u16,
        xmp_packet: Option<&str>,
    ) -> Vec<u8> {
        let make = make.map(|make| format!("{make}\0")).unwrap_or_default();
        let model = format!("{model}\0");
        let capture_time = format!("{capture_time}\0");
        let entry_count = 3 + u32::from(!make.is_empty()) + u32::from(xmp_packet.is_some());
        let texts_start: u32 = 8 + 2 + entry_count * 12 + 4;
        let model_start = texts_start + make.len() as u32;
        let capture_time_start = model_start + model.len() as u32;
        let packet_start = capture_time_start + capture_time.len() as u32;
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend((entry_count as u16).to_le_bytes());
        let mut entry = |tag: u16, kind: u16, count: u32, value: u32| {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        };
        if !make.is_empty() {
            entry(MAKE_TAG, 2, make.len() as u32, texts_start);
        }
        entry(MODEL_TAG, 2, model.len() as u32, model_start);
        entry(ORIENTATION_TAG, 3, 1, u32::from(orientation));
        if let Some(packet) = xmp_packet {
            entry(XMP_PACKET_TAG, 7, packet.len() as u32, packet_start);
        }
        entry(
            CAPTURE_TIME_TAG,
            2,
            capture_time.len() as u32,
            capture_time_start,
        );
        tiff.extend([0; 4]);
        tiff.extend(make.bytes());
        tiff.extend(model.bytes());
        tiff.extend(capture_time.bytes());
        tiff.extend(xmp_packet.unwrap_or_default().bytes());
        tiff
    }

    #[test]
    fn reads_time_camera_and_orientation_from_a_jpeg() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 6)).unwrap();

        let facts = read_capture_facts(&path);

        assert_eq!(facts.camera.model.as_deref(), Some("NIKON D5"));
        assert_eq!(facts.orientation, Orientation::Rotate90);
        assert_eq!(
            facts.capture_time.map(|time| time.to_string()).as_deref(),
            Some("2026-12-01 17:42:08")
        );
    }

    #[test]
    fn a_file_without_exif_has_no_facts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.NEF");
        std::fs::write(&path, b"nothing here").unwrap();

        assert_eq!(read_capture_facts(&path), CaptureFacts::default());
    }
}
