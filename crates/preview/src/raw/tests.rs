use std::io::Cursor;
use std::path::PathBuf;

use photorig_core::{ImageId, Rating};

use chrono::NaiveDate;

use super::*;
use crate::encode_jpeg;
use crate::tiff::ByteOrder::{self, Big, Little};

const FULL_SIZE: (u32, u32) = (1200, 800);
const MIDDLE_SIZE: (u32, u32) = (640, 424);
const SMALL_SIZE: (u32, u32) = (320, 212);

#[derive(Clone)]
enum TagValue {
    Short(Vec<u16>),
    Long(Vec<u32>),
    Ascii(&'static str),
    Undefined(Vec<u8>),
    Rational(Vec<(u32, u32)>),
    SignedRational(Vec<(i32, i32)>),
    IfdPointer(u32),
    Stored {
        value_type: u16,
        count: u32,
        offset: u32,
    },
}

struct TiffWriter {
    byte_order: ByteOrder,
    bytes: Vec<u8>,
}

impl TiffWriter {
    fn new(byte_order: ByteOrder) -> Self {
        Self::with_magic(byte_order, 42)
    }

    fn with_magic(byte_order: ByteOrder, magic: u16) -> Self {
        let mut writer = Self::with_prefix(
            byte_order,
            match byte_order {
                Little => b"II",
                Big => b"MM",
            },
        );
        let magic = writer.u16_bytes(magic);
        writer.bytes.extend_from_slice(&magic);
        writer.bytes.extend_from_slice(&[0; 4]);
        writer
    }

    fn with_prefix(byte_order: ByteOrder, prefix: &[u8]) -> Self {
        Self {
            byte_order,
            bytes: prefix.to_vec(),
        }
    }

    fn u16_bytes(&self, value: u16) -> [u8; 2] {
        match self.byte_order {
            Little => value.to_le_bytes(),
            Big => value.to_be_bytes(),
        }
    }

    fn u32_bytes(&self, value: u32) -> [u8; 4] {
        match self.byte_order {
            Little => value.to_le_bytes(),
            Big => value.to_be_bytes(),
        }
    }

    fn append(&mut self, appended: &[u8]) -> u32 {
        let offset = self.bytes.len() as u32;
        self.bytes.extend_from_slice(appended);
        offset
    }

    fn reserve_inline_ifd(&mut self, tag_count: usize) -> u32 {
        self.append(&vec![0; 2 + tag_count * 12 + 4])
    }

    fn fill_inline_ifd(&mut self, ifd_offset: u32, tags: Vec<(u16, TagValue)>) {
        let reserved_length = 2 + tags.len() * 12 + 4;
        let ifd_bytes = Self::inline_ifd_bytes(self.byte_order, tags);
        assert_eq!(
            ifd_bytes.len(),
            reserved_length,
            "only inline values fit a reserved IFD"
        );
        let start = ifd_offset as usize;
        self.bytes[start..start + reserved_length].copy_from_slice(&ifd_bytes);
    }

    fn inline_ifd_bytes(byte_order: ByteOrder, tags: Vec<(u16, TagValue)>) -> Vec<u8> {
        let mut scratch = Self::with_prefix(byte_order, &[]);
        scratch.append_ifd(tags, 0);
        scratch.bytes
    }

    fn append_ifd(&mut self, mut tags: Vec<(u16, TagValue)>, next_ifd_offset: u32) -> u32 {
        tags.sort_by_key(|(tag, _)| *tag);
        let mut entry_table = Vec::new();
        for (tag, value) in &tags {
            let (value_type, value_count, value_bytes) = self.encode_value(value);
            let inline_or_offset = if value_bytes.len() <= 4 {
                let mut inline = [0; 4];
                inline[..value_bytes.len()].copy_from_slice(&value_bytes);
                inline
            } else {
                let offset = self.append(&value_bytes);
                self.u32_bytes(offset)
            };
            entry_table.extend_from_slice(&self.u16_bytes(*tag));
            entry_table.extend_from_slice(&self.u16_bytes(value_type));
            entry_table.extend_from_slice(&self.u32_bytes(value_count as u32));
            entry_table.extend_from_slice(&inline_or_offset);
        }
        let entry_count = self.u16_bytes(tags.len() as u16);
        let ifd_offset = self.append(&entry_count);
        self.append(&entry_table);
        let next_pointer = self.u32_bytes(next_ifd_offset);
        self.append(&next_pointer);
        ifd_offset
    }

    fn encode_value(&self, value: &TagValue) -> (u16, usize, Vec<u8>) {
        match value {
            TagValue::Short(numbers) => (
                3,
                numbers.len(),
                numbers
                    .iter()
                    .flat_map(|&number| self.u16_bytes(number))
                    .collect(),
            ),
            TagValue::Long(numbers) => (
                4,
                numbers.len(),
                numbers
                    .iter()
                    .flat_map(|&number| self.u32_bytes(number))
                    .collect(),
            ),
            TagValue::Ascii(text) => (2, text.len() + 1, [text.as_bytes(), &[0]].concat()),
            TagValue::IfdPointer(offset) => (13, 1, self.u32_bytes(*offset).to_vec()),
            TagValue::Stored {
                value_type,
                count,
                offset,
            } => (
                *value_type,
                *count as usize,
                self.u32_bytes(*offset).to_vec(),
            ),
            TagValue::Undefined(raw) => (7, raw.len(), raw.clone()),
            TagValue::Rational(pairs) => (
                5,
                pairs.len(),
                pairs
                    .iter()
                    .flat_map(|&(numerator, denominator)| {
                        [self.u32_bytes(numerator), self.u32_bytes(denominator)].concat()
                    })
                    .collect(),
            ),
            TagValue::SignedRational(pairs) => (
                10,
                pairs.len(),
                pairs
                    .iter()
                    .flat_map(|&(numerator, denominator)| {
                        [
                            self.u32_bytes(numerator as u32),
                            self.u32_bytes(denominator as u32),
                        ]
                        .concat()
                    })
                    .collect(),
            ),
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    fn finish(mut self, first_ifd_offset: u32) -> Vec<u8> {
        let pointer = self.u32_bytes(first_ifd_offset);
        self.bytes[4..8].copy_from_slice(&pointer);
        self.bytes
    }
}

fn solid_jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage {
        width,
        height,
        pixels: [90, 120, 150, 255].repeat((width * height) as usize),
    };
    encode_jpeg(&image, 90).unwrap()
}

fn with_exif_segment(jpeg: &[u8], exif_tiff: &[u8]) -> Vec<u8> {
    let payload = [b"Exif\0\0".as_slice(), exif_tiff].concat();
    let segment_length = u16::try_from(payload.len() + 2).unwrap();
    let mut combined = jpeg[..2].to_vec();
    combined.extend([0xFF, 0xE1]);
    combined.extend(segment_length.to_be_bytes());
    combined.extend(payload);
    combined.extend(&jpeg[2..]);
    combined
}

fn jpeg_tags(offset: u32, jpeg: &[u8]) -> Vec<(u16, TagValue)> {
    vec![
        (tag::JPEG_OFFSET, TagValue::Long(vec![offset])),
        (tag::JPEG_LENGTH, TagValue::Long(vec![jpeg.len() as u32])),
    ]
}

struct SyntheticNef {
    outer_byte_order: ByteOrder,
    maker_note_byte_order: ByteOrder,
    orientation: u16,
    exif_serial: Option<&'static str>,
    exif_lens_model: Option<&'static str>,
    xmp_packet: Option<String>,
    maker_note_lens_info: Option<[(u32, u32); 4]>,
    maker_note_serial: &'static str,
    exif_extra_tags: Vec<(u16, TagValue)>,
    gps_tags: Vec<(u16, TagValue)>,
    interoperability_index: Option<&'static str>,
    maker_note_extra_tags: Vec<(u16, TagValue)>,
    sensor_data_length: usize,
}

impl Default for SyntheticNef {
    fn default() -> Self {
        Self {
            outer_byte_order: Little,
            maker_note_byte_order: Little,
            orientation: 1,
            exif_serial: Some("2001234"),
            exif_lens_model: None,
            xmp_packet: None,
            maker_note_lens_info: None,
            maker_note_serial: "NO= 3009999",
            exif_extra_tags: Vec::new(),
            gps_tags: Vec::new(),
            interoperability_index: None,
            maker_note_extra_tags: Vec::new(),
            sensor_data_length: 0,
        }
    }
}

impl SyntheticNef {
    fn maker_note(&self) -> Vec<u8> {
        let mut writer = TiffWriter::new(self.maker_note_byte_order);
        let small_jpeg = solid_jpeg(SMALL_SIZE.0, SMALL_SIZE.1);
        let jpeg_offset = writer.append(&small_jpeg);
        let preview_ifd = writer.append_ifd(jpeg_tags(jpeg_offset, &small_jpeg), 0);
        let mut note_tags = vec![
            (tag::NIKON_SERIAL, TagValue::Ascii(self.maker_note_serial)),
            (tag::NIKON_PREVIEW_IFD, TagValue::Long(vec![preview_ifd])),
        ];
        if let Some(lens_info) = self.maker_note_lens_info {
            note_tags.push((tag::NIKON_LENS_INFO, TagValue::Rational(lens_info.to_vec())));
        }
        note_tags.extend(self.maker_note_extra_tags.clone());
        let note_ifd = writer.append_ifd(note_tags, 0);
        let mut maker_note = b"Nikon\0\x02\x10\0\0".to_vec();
        maker_note.extend(writer.finish(note_ifd));
        maker_note
    }

    fn build(&self) -> Vec<u8> {
        let mut writer = TiffWriter::new(self.outer_byte_order);

        let mut exif_tags = vec![
            (
                tag::DATE_TIME_ORIGINAL,
                TagValue::Ascii("2026:10:03 18:13:16"),
            ),
            (tag::SUBSEC_TIME_ORIGINAL, TagValue::Ascii("31")),
            (tag::MAKER_NOTE, TagValue::Undefined(self.maker_note())),
        ];
        if let Some(serial) = self.exif_serial {
            exif_tags.push((tag::BODY_SERIAL, TagValue::Ascii(serial)));
        }
        if let Some(lens_model) = self.exif_lens_model {
            exif_tags.push((tag::LENS_MODEL, TagValue::Ascii(lens_model)));
        }
        if let Some(index) = self.interoperability_index {
            let interoperability_ifd = writer.append_ifd(
                vec![(tag::INTEROPERABILITY_INDEX, TagValue::Ascii(index))],
                0,
            );
            exif_tags.push((
                tag::INTEROPERABILITY_IFD,
                TagValue::Long(vec![interoperability_ifd]),
            ));
        }
        exif_tags.extend(self.exif_extra_tags.clone());
        let exif_ifd = writer.append_ifd(exif_tags, 0);

        let thumbnail_offset = writer.append(&[7; 16 * 12 * 3]);
        let middle_jpeg = solid_jpeg(MIDDLE_SIZE.0, MIDDLE_SIZE.1);
        let middle_offset = writer.append(&middle_jpeg);
        let middle_ifd = writer.append_ifd(jpeg_tags(middle_offset, &middle_jpeg), 0);
        writer.append(&vec![0x55; self.sensor_data_length]);
        let full_jpeg = solid_jpeg(FULL_SIZE.0, FULL_SIZE.1);
        let full_offset = writer.append(&full_jpeg);
        let full_ifd = writer.append_ifd(jpeg_tags(full_offset, &full_jpeg), 0);

        let mut main_tags = vec![
            (tag::MAKE, TagValue::Ascii("NIKON CORPORATION")),
            (tag::MODEL, TagValue::Ascii("NIKON D750")),
            (tag::ORIENTATION, TagValue::Short(vec![self.orientation])),
            (tag::IMAGE_WIDTH, TagValue::Long(vec![16])),
            (tag::IMAGE_HEIGHT, TagValue::Long(vec![12])),
            (tag::BITS_PER_SAMPLE, TagValue::Short(vec![8, 8, 8])),
            (tag::COMPRESSION, TagValue::Short(vec![1])),
            (tag::PHOTOMETRIC, TagValue::Short(vec![2])),
            (tag::SAMPLES_PER_PIXEL, TagValue::Short(vec![3])),
            (tag::STRIP_OFFSETS, TagValue::Long(vec![thumbnail_offset])),
            (tag::STRIP_BYTE_COUNTS, TagValue::Long(vec![16 * 12 * 3])),
            (tag::SUB_IFDS, TagValue::Long(vec![full_ifd, middle_ifd])),
            (tag::EXIF_IFD, TagValue::Long(vec![exif_ifd])),
        ];
        if !self.gps_tags.is_empty() {
            let gps_ifd = writer.append_ifd(self.gps_tags.clone(), 0);
            main_tags.push((tag::GPS_IFD, TagValue::Long(vec![gps_ifd])));
        }
        if let Some(packet) = &self.xmp_packet {
            main_tags.push((
                tag::XMP_PACKET,
                TagValue::Undefined(packet.clone().into_bytes()),
            ));
        }
        let main_ifd = writer.append_ifd(main_tags, 0);
        writer.finish(main_ifd)
    }
}

fn capture_time_on_fixture_day(
    hour: u32,
    minute: u32,
    second: u32,
    millisecond: u32,
) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 10, 3)
        .unwrap()
        .and_hms_milli_opt(hour, minute, second, millisecond)
        .unwrap()
}

fn kinds_and_sizes(info: &RawInfo) -> Vec<(PreviewKind, u32, u32)> {
    info.previews
        .iter()
        .map(|preview| (preview.kind, preview.width, preview.height))
        .collect()
}

#[test]
fn reads_every_combination_of_byte_orders() {
    for outer_byte_order in [Little, Big] {
        for maker_note_byte_order in [Little, Big] {
            let file_bytes = SyntheticNef {
                outer_byte_order,
                maker_note_byte_order,
                orientation: 8,
                ..Default::default()
            }
            .build();
            let info = RawInfo::from_bytes(&file_bytes).unwrap();
            assert_eq!(
                info.capture_time,
                Some(capture_time_on_fixture_day(18, 13, 16, 310))
            );
            assert_eq!(info.camera.model.as_deref(), Some("NIKON D750"));
            assert_eq!(info.camera.serial.as_deref(), Some("2001234"));
            assert_eq!(info.orientation, Orientation::Rotate270);
            assert_eq!(
                kinds_and_sizes(&info),
                [
                    (PreviewKind::ChainedIfdThumbnail, 16, 12),
                    (PreviewKind::MakerNotePreview, 320, 212),
                    (PreviewKind::SubIfdPreview, 640, 424),
                    (PreviewKind::SubIfdPreview, 1200, 800),
                ],
                "{outer_byte_order:?}/{maker_note_byte_order:?}"
            );
            for preview in &info.previews[1..] {
                assert_eq!(
                    preview.slice(&file_bytes).unwrap(),
                    solid_jpeg(preview.width, preview.height)
                );
            }
            let info_from_reader = RawInfo::from_reader(&mut Cursor::new(&file_bytes)).unwrap();
            assert_eq!(info_from_reader, info);
        }
    }
}

#[test]
fn picks_the_smallest_preview_that_is_big_enough() {
    let info = RawInfo::from_bytes(&SyntheticNef::default().build()).unwrap();
    let chosen_width = |long_edge| info.preview_for(long_edge).unwrap().width;
    assert_eq!(chosen_width(100), 320);
    assert_eq!(chosen_width(320), 320);
    assert_eq!(chosen_width(321), 640);
    assert_eq!(chosen_width(2048), 1200, "nothing big enough: the largest");
    assert_eq!(info.full_jpeg().unwrap().width, 1200);
}

#[test]
fn falls_back_to_the_uncompressed_thumbnail_when_no_jpeg_exists() {
    let file_bytes = SyntheticNef::default().build();
    let mut info = RawInfo::from_bytes(&file_bytes).unwrap();
    info.previews
        .retain(|preview| preview.format == PreviewFormat::UncompressedRgb);
    assert!(info.full_jpeg().is_none());
    let rendered = render_from_bytes(&info, &file_bytes, 8).unwrap();
    assert_eq!((rendered.width, rendered.height), (8, 6));
    assert_eq!(rendered.pixels[..4], [7, 7, 7, 255]);
}

#[test]
fn renders_upright_from_bytes_and_from_a_file() {
    let file_bytes = SyntheticNef {
        orientation: 6,
        ..Default::default()
    }
    .build();
    let temporary_directory = tempfile::tempdir().unwrap();
    let nef_path = temporary_directory.path().join("DSC_0001.NEF");
    std::fs::write(&nef_path, &file_bytes).unwrap();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();
    let from_bytes = render_from_bytes(&info, &file_bytes, 320).unwrap();
    assert_eq!((from_bytes.width, from_bytes.height), (212, 320));
    let from_file = RawFile::open(&nef_path).unwrap().render(320).unwrap();
    assert_eq!(from_file, from_bytes);
}

#[test]
fn falls_back_to_another_preview_when_the_best_one_is_damaged() {
    let mut file_bytes = SyntheticNef::default().build();
    let info = RawInfo::from_bytes(&file_bytes).unwrap();
    let best = *info.preview_for(320).unwrap();
    let best_start = best.file_offset as usize;
    file_bytes[best_start..best_start + best.byte_length as usize].fill(0);
    let rendered = render_from_bytes(&info, &file_bytes, 320).unwrap();
    assert_eq!(rendered.width, 320);
}

#[test]
fn takes_the_serial_from_the_maker_note_when_exif_lacks_it() {
    let file_bytes = SyntheticNef {
        exif_serial: None,
        ..Default::default()
    }
    .build();
    let info = RawInfo::from_bytes(&file_bytes).unwrap();
    assert_eq!(info.camera.serial.as_deref(), Some("NO= 3009999"));
}

#[test]
fn follows_chained_and_nested_sub_ifds_and_survives_loops() {
    for byte_order in [Little, Big] {
        let mut writer = TiffWriter::new(byte_order);
        let chain_head_jpeg = solid_jpeg(64, 48);
        let chained_jpeg = solid_jpeg(96, 64);
        let nested_jpeg = solid_jpeg(128, 80);
        let chain_head_offset = writer.append(&chain_head_jpeg);
        let chained_offset = writer.append(&chained_jpeg);
        let nested_offset = writer.append(&nested_jpeg);

        let nested_ifd = writer.append_ifd(jpeg_tags(nested_offset, &nested_jpeg), 0);
        let mut chained_tags = jpeg_tags(chained_offset, &chained_jpeg);
        chained_tags.push((tag::SUB_IFDS, TagValue::Long(vec![nested_ifd])));
        let chained_ifd = writer.append_ifd(chained_tags, 0);
        let chain_head_ifd =
            writer.append_ifd(jpeg_tags(chain_head_offset, &chain_head_jpeg), chained_ifd);

        let main_ifd = writer.append_ifd(
            vec![(tag::SUB_IFDS, TagValue::Long(vec![chain_head_ifd]))],
            0,
        );
        let next_pointer_start = main_ifd as usize + 2 + 12;
        let pointer_back_to_main = writer.u32_bytes(main_ifd);
        writer.bytes[next_pointer_start..next_pointer_start + 4]
            .copy_from_slice(&pointer_back_to_main);

        let info = RawInfo::from_bytes(&writer.finish(main_ifd)).unwrap();
        let widths: Vec<u32> = info.previews.iter().map(|preview| preview.width).collect();
        assert_eq!(widths, [64, 96, 128]);
    }
}

struct CountingReader {
    contents: Cursor<Vec<u8>>,
    bytes_read: usize,
}

impl Read for CountingReader {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        let read_length = self.contents.read(destination)?;
        self.bytes_read += read_length;
        Ok(read_length)
    }
}

impl Seek for CountingReader {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        self.contents.seek(target)
    }
}

#[test]
fn reads_only_a_small_part_of_a_file() {
    let file_bytes = SyntheticNef {
        sensor_data_length: 4_000_000,
        ..Default::default()
    }
    .build();
    let mut reader = CountingReader {
        contents: Cursor::new(file_bytes),
        bytes_read: 0,
    };
    let info = RawInfo::from_reader(&mut reader).unwrap();
    let thumbnail = info.preview_for(320).unwrap();
    thumbnail.read(&mut reader).unwrap();
    assert!(
        reader.bytes_read < 128 * 1024,
        "read {} bytes",
        reader.bytes_read
    );
}

struct ReaderFailingAfterTheFirstPage(Cursor<Vec<u8>>);

impl Read for ReaderFailingAfterTheFirstPage {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        if self.0.position() > 0 {
            return Err(std::io::Error::other("card removed"));
        }
        self.0.read(destination)
    }
}

impl Seek for ReaderFailingAfterTheFirstPage {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(target)
    }
}

#[test]
fn reports_io_errors_instead_of_treating_them_as_missing_tags() {
    let file_bytes = SyntheticNef {
        sensor_data_length: 100_000,
        ..Default::default()
    }
    .build();
    let mut reader = ReaderFailingAfterTheFirstPage(Cursor::new(file_bytes));
    let result = RawInfo::from_reader(&mut reader);
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
}

#[test]
fn rejects_files_that_are_not_tiff() {
    for file_bytes in [
        &b""[..],
        b"II",
        b"\xFF\xD8\xFF\xE0 a jpeg",
        b"II\x2b\0\x08\0\0\0",
    ] {
        assert!(matches!(
            RawInfo::from_bytes(file_bytes),
            Err(Error::NotTiff)
        ));
    }
}

fn parse_and_render_ignoring_errors(file_bytes: &[u8]) {
    if let Ok(info) = RawInfo::from_bytes(file_bytes) {
        assert!(
            info.previews
                .iter()
                .all(|preview| preview.slice(file_bytes).is_ok())
        );
        let _ = render_from_bytes(&info, file_bytes, 64);
    }
    let _ = RawInfo::from_reader(&mut Cursor::new(file_bytes));
}

fn xorshift_below(state: &mut u64, limit: usize) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state % limit as u64) as usize
}

#[test]
fn never_panics_on_truncated_or_corrupted_input() {
    let intact = SyntheticNef {
        orientation: 6,
        ..Default::default()
    }
    .build();
    for truncated_length in (0..intact.len()).step_by(61) {
        parse_and_render_ignoring_errors(&intact[..truncated_length]);
    }
    let mut random_state = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..600 {
        let mut corrupted = intact.clone();
        for _ in 0..8 {
            let position = xorshift_below(&mut random_state, corrupted.len());
            corrupted[position] = xorshift_below(&mut random_state, 256) as u8;
        }
        parse_and_render_ignoring_errors(&corrupted);
    }
}

#[test]
fn fills_the_header_fields_of_an_image_record() {
    let info = RawInfo::from_bytes(&SyntheticNef::default().build()).unwrap();
    let mut record = ImageRecord {
        id: ImageId(1),
        path: PathBuf::from("DSC_0001.NEF"),
        companion: None,
        voice_memo: None,
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Rotate90,
        file_size: 5,
        tagged: true,
        rating: Rating(3),
        label: None,
        shooting: Default::default(),
    };
    info.apply_to(&mut record);
    assert_eq!(record.capture_time, info.capture_time);
    assert_eq!(record.camera, info.camera);
    assert_eq!(record.orientation, Orientation::Normal);
    assert!(record.tagged && record.rating == Rating(3));
}

#[test]
fn reads_the_lens_model_from_exif_and_prefers_it_to_the_maker_note() {
    let file_bytes = SyntheticNef {
        exif_lens_model: Some("NIKKOR Z 24-70mm f/4 S"),
        maker_note_lens_info: Some([(24, 1), (70, 1), (4, 1), (4, 1)]),
        ..Default::default()
    }
    .build();

    let info = RawInfo::from_bytes(&file_bytes).unwrap();

    assert_eq!(info.lens.as_deref(), Some("NIKKOR Z 24-70mm f/4 S"));
}

#[test]
fn describes_the_lens_from_the_maker_note_when_exif_names_none() {
    let describe = |lens_info| {
        let file_bytes = SyntheticNef {
            maker_note_lens_info: Some(lens_info),
            ..Default::default()
        }
        .build();
        RawInfo::from_bytes(&file_bytes).unwrap().lens
    };

    assert_eq!(
        describe([(24, 1), (70, 1), (28, 10), (28, 10)]).as_deref(),
        Some("24-70mm f/2.8")
    );
    assert_eq!(
        describe([(50, 1), (50, 1), (18, 10), (18, 10)]).as_deref(),
        Some("50mm f/1.8")
    );
    assert_eq!(
        describe([(70, 1), (300, 1), (45, 10), (56, 10)]).as_deref(),
        Some("70-300mm f/4.5-5.6")
    );
    assert_eq!(describe([(0, 1), (0, 1), (0, 1), (0, 1)]), None);
}

#[test]
fn a_file_that_names_no_lens_has_none() {
    let file_bytes = SyntheticNef::default().build();

    assert_eq!(RawInfo::from_bytes(&file_bytes).unwrap().lens, None);
}

fn nikon_xmp_packet(rating_property: &str) -> String {
    format!(
        concat!(
            r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>"#,
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">"#,
            r#"<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" {attribute}>"#,
            r#"<xmp:CreatorTool>NIKON Z 6 Ver.03.40</xmp:CreatorTool>{element}</rdf:Description>"#,
            r#"<rdf:Description rdf:about="" xmlns:crd="http://ns.adobe.com/camera-raw-defaults/1.0/">"#,
            r#"<crd:Exposure2012>0.00</crd:Exposure2012></rdf:Description></rdf:RDF></x:xmpmeta>"#,
        ),
        attribute = rating_property
            .strip_prefix("attribute:")
            .map(|value| format!(r#"xmp:Rating="{value}""#))
            .unwrap_or_default(),
        element = rating_property
            .strip_prefix("element:")
            .map(|value| format!("<xmp:Rating>{value}</xmp:Rating> "))
            .unwrap_or_default(),
    )
}

fn in_camera_rating_of(packet: Option<String>, outer_byte_order: ByteOrder) -> Option<Rating> {
    let file_bytes = SyntheticNef {
        outer_byte_order,
        xmp_packet: packet,
        ..Default::default()
    }
    .build();
    RawInfo::from_bytes(&file_bytes).unwrap().in_camera_rating
}

#[test]
fn reads_the_rating_the_camera_wrote_into_the_embedded_xmp_packet() {
    for byte_order in [Little, Big] {
        for stars in 1..=5u8 {
            let as_element = nikon_xmp_packet(&format!("element:{stars}"));
            let as_attribute = nikon_xmp_packet(&format!("attribute:{stars}"));

            assert_eq!(
                in_camera_rating_of(Some(as_element), byte_order),
                Some(Rating(stars))
            );
            assert_eq!(
                in_camera_rating_of(Some(as_attribute), byte_order),
                Some(Rating(stars))
            );
        }
    }
}

#[test]
fn the_zero_every_nikon_writes_by_default_is_no_rating() {
    let packet = nikon_xmp_packet("element:0");

    assert_eq!(in_camera_rating_of(Some(packet), Little), None);
}

#[test]
fn rejected_and_out_of_range_ratings_are_no_rating() {
    for text in ["-1", "6", "99", "five", ""] {
        let packet = nikon_xmp_packet(&format!("element:{text}"));

        assert_eq!(in_camera_rating_of(Some(packet), Little), None, "{text:?}");
    }
}

#[test]
fn a_packet_without_a_rating_or_a_file_without_a_packet_has_no_rating() {
    assert_eq!(
        in_camera_rating_of(Some(nikon_xmp_packet("")), Little),
        None
    );
    assert_eq!(in_camera_rating_of(None, Little), None);
}

#[test]
fn the_in_camera_rating_lands_on_the_record_and_no_rating_leaves_it_alone() {
    let rated = RawInfo {
        in_camera_rating: Some(Rating(4)),
        ..RawInfo::default()
    };
    let mut record = ImageRecord {
        id: ImageId(1),
        path: PathBuf::from("DSC_0001.NEF"),
        companion: None,
        voice_memo: None,
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Normal,
        file_size: 5,
        tagged: false,
        rating: Rating(0),
        label: None,
        shooting: Default::default(),
    };

    RawInfo::default().apply_to(&mut record);
    assert_eq!(record.rating, Rating(0));
    rated.apply_to(&mut record);
    assert_eq!(record.rating, Rating(4));
}

mod camera_data;
mod canon_cr3;
mod formats;
mod fujifilm;
mod mpf;

const LATITUDE_REF: u16 = 0x0001;
const LATITUDE: u16 = 0x0002;
const LONGITUDE_REF: u16 = 0x0003;
const LONGITUDE: u16 = 0x0004;
const ALTITUDE_REF: u16 = 0x0005;
const ALTITUDE: u16 = 0x0006;
const TIME_STAMP: u16 = 0x0007;
const GPS_STATUS: u16 = 0x0009;
const DATE_STAMP: u16 = 0x001D;

fn info_with_gps(gps_tags: Vec<(u16, TagValue)>) -> RawInfo {
    let nef = SyntheticNef {
        gps_tags,
        ..SyntheticNef::default()
    };
    RawInfo::from_bytes(&nef.build()).unwrap()
}

fn stockholm_gps_tags() -> Vec<(u16, TagValue)> {
    vec![
        (LATITUDE_REF, TagValue::Ascii("N")),
        (
            LATITUDE,
            TagValue::Rational(vec![(59, 1), (19, 1), (3000, 100)]),
        ),
        (LONGITUDE_REF, TagValue::Ascii("W")),
        (LONGITUDE, TagValue::Rational(vec![(18, 1), (3, 1), (0, 1)])),
        (
            ALTITUDE_REF,
            TagValue::Stored {
                value_type: 1,
                count: 1,
                offset: 1,
            },
        ),
        (ALTITUDE, TagValue::Rational(vec![(125, 10)])),
        (
            TIME_STAMP,
            TagValue::Rational(vec![(14, 1), (5, 1), (9500, 1000)]),
        ),
        (DATE_STAMP, TagValue::Ascii("2026:10:03")),
    ]
}

#[test]
fn reads_the_position_altitude_and_utc_time_of_a_gps_fix() {
    let fix = info_with_gps(stockholm_gps_tags()).gps.unwrap();

    assert!((fix.latitude_degrees - (59.0 + 19.0 / 60.0 + 30.0 / 3600.0)).abs() < 1e-9);
    assert!((fix.longitude_degrees + (18.0 + 3.0 / 60.0)).abs() < 1e-9);
    assert_eq!(fix.altitude_metres, Some(-12.5));
    assert_eq!(fix.utc_date, NaiveDate::from_ymd_opt(2026, 10, 3));
    assert_eq!(
        fix.utc_time,
        chrono::NaiveTime::from_hms_milli_opt(14, 5, 9, 500)
    );
}

#[test]
fn a_photo_without_a_gps_directory_has_no_fix() {
    assert_eq!(info_with_gps(Vec::new()).gps, None);
}

#[test]
fn a_fix_the_camera_marked_void_is_no_fix() {
    let mut tags = stockholm_gps_tags();
    tags.push((GPS_STATUS, TagValue::Ascii("V")));

    assert_eq!(info_with_gps(tags).gps, None);
}

#[test]
fn coordinates_without_a_usable_position_are_no_fix() {
    let unusable = vec![
        (LATITUDE_REF, TagValue::Ascii("N")),
        (LATITUDE, TagValue::Rational(vec![(0, 0), (0, 0), (0, 0)])),
        (LONGITUDE_REF, TagValue::Ascii("E")),
        (
            LONGITUDE,
            TagValue::Rational(vec![(200, 1), (0, 1), (0, 1)]),
        ),
    ];

    assert_eq!(info_with_gps(unusable).gps, None);
}

#[test]
fn a_fix_may_lack_altitude_and_time() {
    let tags = stockholm_gps_tags()
        .into_iter()
        .filter(|(tag, _)| ![ALTITUDE_REF, ALTITUDE, TIME_STAMP, DATE_STAMP].contains(tag))
        .collect();

    let fix = info_with_gps(tags).gps.unwrap();

    assert_eq!(
        (fix.altitude_metres, fix.utc_date, fix.utc_time),
        (None, None, None)
    );
}

fn info_with_offset(offset: &'static str) -> RawInfo {
    let nef = SyntheticNef {
        exif_extra_tags: vec![(tag::OFFSET_TIME_ORIGINAL, TagValue::Ascii(offset))],
        ..SyntheticNef::default()
    };
    RawInfo::from_bytes(&nef.build()).unwrap()
}

#[test]
fn reads_the_utc_offset_of_the_capture_time() {
    assert_eq!(
        info_with_offset("+02:00").capture_offset.as_deref(),
        Some("+02:00")
    );
    assert_eq!(
        info_with_offset("-09:30").capture_offset.as_deref(),
        Some("-09:30")
    );
}

#[test]
fn a_utc_offset_that_is_not_hours_and_minutes_is_ignored() {
    assert_eq!(info_with_offset("   :  ").capture_offset, None);
    assert_eq!(info_with_offset("+2").capture_offset, None);
}

fn color_space_of(nef: SyntheticNef) -> Option<CameraColorSpace> {
    RawInfo::from_bytes(&nef.build()).unwrap().color_space
}

fn exif_color_space(value: u16) -> Vec<(u16, TagValue)> {
    vec![(tag::COLOR_SPACE, TagValue::Short(vec![value]))]
}

#[test]
fn exif_color_space_one_is_srgb() {
    let nef = SyntheticNef {
        exif_extra_tags: exif_color_space(1),
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::Srgb));
}

#[test]
fn uncalibrated_with_the_r03_option_file_index_is_adobe_rgb() {
    let nef = SyntheticNef {
        exif_extra_tags: exif_color_space(0xFFFF),
        interoperability_index: Some("R03"),
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::AdobeRgb));
}

#[test]
fn uncalibrated_without_an_interoperability_index_stays_uncalibrated() {
    let nef = SyntheticNef {
        exif_extra_tags: exif_color_space(0xFFFF),
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::Uncalibrated));
}

#[test]
fn the_r98_index_alone_says_srgb() {
    let nef = SyntheticNef {
        interoperability_index: Some("R98"),
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::Srgb));
}

#[test]
fn a_nikon_maker_note_naming_adobe_rgb_decides_when_exif_says_nothing() {
    let nef = SyntheticNef {
        maker_note_extra_tags: vec![(tag::NIKON_COLOR_SPACE, TagValue::Short(vec![2]))],
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::AdobeRgb));
}

#[test]
fn a_nikon_maker_note_names_the_space_an_uncalibrated_exif_leaves_open() {
    let nef = SyntheticNef {
        exif_extra_tags: exif_color_space(0xFFFF),
        maker_note_extra_tags: vec![(tag::NIKON_COLOR_SPACE, TagValue::Short(vec![2]))],
        ..SyntheticNef::default()
    };

    assert_eq!(color_space_of(nef), Some(CameraColorSpace::AdobeRgb));
}

#[test]
fn a_file_that_names_no_color_space_has_none() {
    assert_eq!(color_space_of(SyntheticNef::default()), None);
}
