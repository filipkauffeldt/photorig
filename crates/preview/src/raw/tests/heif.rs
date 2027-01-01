use super::canon_cr3::{CANON_METADATA_UUID, camera_tiff, exif_tiff, iso_box, uuid_box};
use super::*;

const PICTURE_SIZE: (u32, u32) = (600, 400);
const STAMP_SIZE: (u32, u32) = (160, 120);

struct SyntheticHeif {
    quarter_turns_anticlockwise: Option<u8>,
    thumbnail_in_exif: bool,
    jpeg_item: bool,
}

impl Default for SyntheticHeif {
    fn default() -> Self {
        Self {
            quarter_turns_anticlockwise: Some(3),
            thumbnail_in_exif: true,
            jpeg_item: false,
        }
    }
}

impl SyntheticHeif {
    fn build(&self) -> Vec<u8> {
        let file_type = iso_box(b"ftyp", b"heic\0\0\0\0mif1heic");
        let items = self.items();
        let meta_length = self.meta_box(&items, 0).len();
        let data_start = file_type.len() + meta_length + 8;
        let data: Vec<u8> = items.iter().flat_map(|(_, bytes)| bytes.clone()).collect();
        [
            file_type,
            self.meta_box(&items, data_start),
            iso_box(b"mdat", &data),
        ]
        .concat()
    }

    fn items(&self) -> Vec<(&'static [u8], Vec<u8>)> {
        let xmp = br#"<x:xmpmeta><rdf:Description xmp:Rating="4"/></x:xmpmeta>"#;
        let exif_header = [&6u32.to_be_bytes()[..], b"Exif\0\0"].concat();
        let mut items: Vec<(&'static [u8], Vec<u8>)> = vec![
            (b"hvc1\0", b"pictures".to_vec()),
            (b"Exif\0", [exif_header, self.exif()].concat()),
            (b"mime\0application/rdf+xml\0", xmp.to_vec()),
        ];
        if self.jpeg_item {
            items.push((b"jpeg\0", solid_jpeg(STAMP_SIZE.0, STAMP_SIZE.1)));
        }
        items
    }

    fn exif(&self) -> Vec<u8> {
        let mut writer = TiffWriter::new(Little);
        let thumbnail_ifd = match self.thumbnail_in_exif {
            true => {
                let jpeg = solid_jpeg(STAMP_SIZE.0, STAMP_SIZE.1);
                let offset = writer.append(&jpeg);
                writer.append_ifd(jpeg_tags(offset, &jpeg), 0)
            }
            false => 0,
        };
        let taken = TagValue::Ascii("2026:12:01 11:30:00");
        let exif_ifd = writer.append_ifd(vec![(tag::DATE_TIME_ORIGINAL, taken)], 0);
        let main_ifd = writer.append_ifd(
            vec![
                (tag::MODEL, TagValue::Ascii("NIKON Z 8")),
                (tag::ORIENTATION, TagValue::Short(vec![8])),
                (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
            ],
            thumbnail_ifd,
        );
        writer.finish(main_ifd)
    }

    fn meta_box(&self, items: &[(&'static [u8], Vec<u8>)], data_start: usize) -> Vec<u8> {
        let mut entries = vec![0; 4];
        entries.extend((items.len() as u16).to_be_bytes());
        let mut locations = vec![1, 0, 0, 0, 0x44, 0];
        locations.extend((items.len() as u16).to_be_bytes());
        let mut offset = data_start as u32;
        for (position, (kind, bytes)) in items.iter().enumerate() {
            let id = (position as u16 + 1).to_be_bytes();
            entries.extend(iso_box(
                b"infe",
                &[&[2, 0, 0, 0][..], &id, &[0, 0], kind].concat(),
            ));
            locations.extend([&id[..], &[0, 0, 0, 0, 0, 1]].concat());
            locations.extend(offset.to_be_bytes());
            locations.extend((bytes.len() as u32).to_be_bytes());
            offset += bytes.len() as u32;
        }
        let size = [PICTURE_SIZE.0, PICTURE_SIZE.1].map(u32::to_be_bytes);
        let mut properties = iso_box(b"ispe", &[&[0; 4][..], &size.concat()].concat());
        let mut of_primary = vec![0x81];
        if let Some(turns) = self.quarter_turns_anticlockwise {
            properties.extend(iso_box(b"irot", &[turns]));
            of_primary.push(0x82);
        }
        let associations = [
            &[0, 0, 0, 0, 0, 0, 0, 1, 0, 1][..],
            &[of_primary.len() as u8],
            &of_primary,
        ]
        .concat();
        let children = [
            iso_box(b"pitm", &[0, 0, 0, 0, 0, 1]),
            iso_box(b"iinf", &entries),
            iso_box(b"iloc", &locations),
            iso_box(
                b"iprp",
                &[
                    iso_box(b"ipco", &properties),
                    iso_box(b"ipma", &associations),
                ]
                .concat(),
            ),
        ];
        iso_box(b"meta", &[vec![0; 4], children.concat()].concat())
    }
}

fn stamp_of(info: &RawInfo) -> Option<(PreviewKind, u32, u32)> {
    let stamp = info.hevc_picture?.stamp?;
    Some((stamp.kind, stamp.width, stamp.height))
}

#[test]
fn a_heif_gives_its_exif_its_rating_and_its_own_rotation() {
    let info = RawInfo::from_bytes(&SyntheticHeif::default().build()).unwrap();

    assert_eq!(info.camera.model.as_deref(), Some("NIKON Z 8"));
    assert_eq!(info.capture_time, "2026-12-01T11:30:00".parse().ok());
    assert_eq!(info.orientation, Orientation::Rotate90);
    assert_eq!(info.pixel_size, Some(PICTURE_SIZE));
    assert_eq!(info.in_camera_rating, Some(Rating::new(4).unwrap()));
    let without_rotation = SyntheticHeif {
        quarter_turns_anticlockwise: None,
        ..SyntheticHeif::default()
    };
    let info = RawInfo::from_bytes(&without_rotation.build()).unwrap();
    assert_eq!(info.orientation, Orientation::Rotate270);
}

#[test]
fn the_capture_header_of_a_heif_agrees_with_its_whole_header() {
    let file_bytes = SyntheticHeif::default().build();
    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    let capture = CaptureHeader::from_reader(&mut Cursor::new(&file_bytes)).unwrap();

    let agreeing = CaptureHeader {
        capture_time: info.capture_time,
        camera: info.camera,
        orientation: info.orientation,
        shooting: info.shooting,
        in_camera_rating: info.in_camera_rating,
        may_be_framed: false,
    };
    assert_eq!(capture, agreeing);
}

#[test]
fn only_the_stamp_of_a_heif_can_be_rendered_trimmed_of_its_bars_and_upright() {
    let file_bytes = SyntheticHeif::default().build();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("DSC_0001.HIF");
    std::fs::write(&path, &file_bytes).unwrap();

    let mut file = RawFile::open(&path).unwrap();
    let rendered = file.render(320).unwrap();

    assert_eq!((rendered.width, rendered.height), (107, 160));
    assert_eq!(file.info.full_jpeg(), None);
    assert!(matches!(
        file.info.require_preview_for(u32::MAX),
        Err(Error::HevcPicture)
    ));
    assert!(matches!(
        render_from_bytes(&file.info, &file_bytes, 320),
        Err(Error::HevcPicture)
    ));
}

#[test]
fn a_heif_takes_its_stamp_from_exif_or_else_from_a_jpeg_item() {
    let cases = [
        (true, false, Some((PreviewKind::LetterboxedStamp, 160, 120))),
        (false, true, Some((PreviewKind::LetterboxedStamp, 160, 120))),
        (false, false, None),
    ];
    for (thumbnail_in_exif, jpeg_item, stamp) in cases {
        let heif = SyntheticHeif {
            thumbnail_in_exif,
            jpeg_item,
            ..SyntheticHeif::default()
        };

        let info = RawInfo::from_bytes(&heif.build()).unwrap();

        assert_eq!(stamp_of(&info), stamp, "{thumbnail_in_exif} {jpeg_item}");
    }
}

#[test]
fn a_raw_shot_in_hdr_pq_says_its_picture_is_hevc() {
    let thumbnail = [
        &[1, 0, 0, 0, 0, 2, 1, 64, 0, 214, 255, 255, 0, 0, 0, 28][..],
        &iso_box(b"CISZ", &[0; 12]),
    ]
    .concat();
    let metadata = [
        iso_box(b"CMT1", &camera_tiff(1)),
        iso_box(b"CMT2", &exif_tiff()),
        iso_box(b"THMB", &thumbnail),
    ];
    let movie = iso_box(b"moov", &uuid_box(CANON_METADATA_UUID, &metadata.concat()));
    let file_bytes = [iso_box(b"ftyp", b"crx \0\0\0\x01crx isom"), movie].concat();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(info.camera_make.as_deref(), Some("Canon"));
    assert!(matches!(
        render_from_bytes(&info, &file_bytes, 320),
        Err(Error::HevcPicture)
    ));
}

#[test]
fn never_panics_on_a_truncated_or_corrupted_heif() {
    let heif = SyntheticHeif {
        jpeg_item: true,
        ..SyntheticHeif::default()
    };
    let intact = heif.build();
    for truncated_length in (0..intact.len()).step_by(7) {
        parse_and_render_ignoring_errors(&intact[..truncated_length]);
    }
    let header_length = intact.len().min(700);
    let mut random_state = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..2000 {
        let mut corrupted = intact.clone();
        for _ in 0..4 {
            let position = xorshift_below(&mut random_state, header_length);
            corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
        }
        parse_and_render_ignoring_errors(&corrupted);
    }
}
